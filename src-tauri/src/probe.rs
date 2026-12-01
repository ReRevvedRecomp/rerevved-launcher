use crate::error::{Error, Result};
use crate::folder::GameFolder;
use crate::fsguard;
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use toml_edit::{DocumentMut, Item};

pub const REXGLUE_EXE: &str = "rexglue.exe";
pub const DEFAULT_PORT: u16 = 30100;

/// Seconds the probe itself waits for the router. The launcher kills it a
/// little later if it still has not ended.
const PROBE_TIMEOUT_SECS: u64 = 20;
const KILL_GRACE_SECS: u64 = 10;
const MAX_OUTPUT_BYTES: u64 = 64 * 1024;
const NO_CHECK: &str = "This game version has no network check.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Open,
    Failed,
    Timeout,
}

impl State {
    fn exit_code(self) -> i32 {
        match self {
            State::Open => 0,
            State::Failed => 1,
            State::Timeout => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Failure {
    None,
    NoNetwork,
    NoDiscovery,
    NoRouter,
    PortsTaken,
    SharedAddress,
    Refused,
    Other,
}

#[derive(Deserialize)]
struct RawReading {
    state: String,
    failure: String,
    address: String,
    port: u16,
    public_network: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Reading {
    state: State,
    failure: Failure,
    address: String,
    port: u16,
    public_network: bool,
}

#[derive(Debug, Default)]
pub struct Output {
    pub code: Option<i32>,
    pub stdout_truncated: bool,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Unusable {
    /// This rexglue does not know the `online-probe` command.
    NoCheck,
    Error(String),
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    Open,
    Problem,
    Unavailable,
    Error,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct NetworkCheck {
    pub status: Status,
    pub port: u16,
    pub summary: String,
    pub detail: String,
    pub address: Option<String>,
    pub outside_port: Option<u16>,
}

/// `online_host_port` when it is a plain integer from 1 to 65535 at the top
/// level, as the game accepts. Anything else means the default.
pub fn port_from_config(doc: &DocumentMut) -> u16 {
    doc.get("online_host_port")
        .and_then(Item::as_integer)
        .and_then(|port| u16::try_from(port).ok())
        .filter(|port| *port != 0)
        .unwrap_or(DEFAULT_PORT)
}

fn parse_state(text: &str) -> Option<State> {
    match text {
        "open" => Some(State::Open),
        "failed" => Some(State::Failed),
        "timeout" => Some(State::Timeout),
        _ => None,
    }
}

fn parse_failure(text: &str) -> Failure {
    match text {
        "none" => Failure::None,
        "no_network" => Failure::NoNetwork,
        "no_discovery" => Failure::NoDiscovery,
        "no_router" => Failure::NoRouter,
        "ports_taken" => Failure::PortsTaken,
        "shared_address" => Failure::SharedAddress,
        "refused" => Failure::Refused,
        _ => Failure::Other,
    }
}

fn first_line(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let line = text.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("");
    line.chars().filter(|c| !c.is_control()).take(160).collect()
}

/// CLI11 exit codes for a missing required subcommand (RequiredError) and an
/// unexpected argument (ExtrasError), which is what a rexglue without the
/// command answers.
const CLI_REQUIRED_ERROR: i32 = 106;

fn is_missing_command(output: &Output, stdout: &str) -> bool {
    if !stdout.trim().is_empty() || matches!(output.code, Some(0..=2)) {
        return false;
    }
    let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
    output.code == Some(CLI_REQUIRED_ERROR)
        || stderr.contains("a subcommand is required")
        || (stderr.contains("was not expected") && stderr.contains("online-probe"))
}

/// Exactly one JSON object on stdout, whose state agrees with the exit code
/// (0 open, 1 failed, 2 timeout). No JSON and a CLI parse error (see
/// `is_missing_command`) is a rexglue that predates the command.
pub fn interpret(output: &Output) -> std::result::Result<Reading, Unusable> {
    if output.stdout_truncated {
        return Err(Unusable::Error(
            "The network check printed far more than expected, so it was ignored.".to_string(),
        ));
    }
    let Ok(stdout) = std::str::from_utf8(&output.stdout) else {
        return Err(Unusable::Error(
            "The network check returned text that is not valid UTF-8, so it was ignored.".to_string(),
        ));
    };
    let object = serde_json::from_str::<serde_json::Value>(stdout.trim())
        .ok()
        .filter(serde_json::Value::is_object);
    let raw = match object.and_then(|value| serde_json::from_value::<RawReading>(value).ok()) {
        Some(raw) => raw,
        None => {
            if is_missing_command(output, stdout) {
                return Err(Unusable::NoCheck);
            }
            let code = output.code.map_or("none".to_string(), |c| c.to_string());
            let mut message =
                format!("The network check gave no usable result (exit code {code}).");
            let line = first_line(&output.stderr);
            if !line.is_empty() {
                message.push_str(&format!(" It said: {line}"));
            }
            return Err(Unusable::Error(message));
        }
    };
    let mismatch = || {
        Unusable::Error(
            "The network check result did not match its exit code, so it was ignored.".to_string(),
        )
    };
    let state = parse_state(&raw.state).ok_or_else(mismatch)?;
    let failure = parse_failure(&raw.failure);
    if output.code != Some(state.exit_code()) || (state == State::Open && failure != Failure::None) {
        return Err(mismatch());
    }
    Ok(Reading {
        state,
        failure,
        address: raw.address.trim().to_string(),
        port: raw.port,
        public_network: raw.public_network,
    })
}

fn problem(port: u16, summary: &str, detail: String) -> NetworkCheck {
    NetworkCheck {
        status: Status::Problem,
        port,
        summary: summary.to_string(),
        detail,
        address: None,
        outside_port: None,
    }
}

/// Wording follows the Router check section of the SDK online server docs.
pub fn describe(port: u16, reading: &Reading) -> NetworkCheck {
    match reading.state {
        State::Open => {
            let outside = (reading.port != 0).then_some(reading.port);
            let address = (!reading.address.is_empty()).then(|| reading.address.clone());
            let detail = match (&address, outside) {
                (Some(a), Some(p)) => format!(
                    "Friends reach you at {a}, outside port {p}. The check removed its test mapping again. Host Game opens it when you host."
                ),
                _ => "The check removed its test mapping again. Host Game opens it when you host."
                    .to_string(),
            };
            NetworkCheck {
                status: Status::Open,
                port,
                summary: format!("Your router opened UDP port {port}."),
                detail,
                address,
                outside_port: outside,
            }
        }
        State::Timeout => problem(
            port,
            "The router did not answer in time.",
            "Check again. If it keeps happening, turn on UPnP or NAT-PMP in the router, or host with the script.".to_string(),
        ),
        State::Failed => match reading.failure {
            Failure::NoNetwork => problem(
                port,
                "No network connection was found.",
                "This PC has no connection with a default gateway. Connect to your network and check again.".to_string(),
            ),
            Failure::NoDiscovery => problem(
                port,
                "Windows network discovery is switched off.",
                "Nothing answered, and the Windows service SSDP Discovery is disabled. Open the Services app, set SSDP Discovery to Manual, and check again.".to_string(),
            ),
            Failure::NoRouter => {
                let mut detail = "Turn on UPnP or NAT-PMP in the router's settings. Either one is enough. Some shared networks, such as dorms and hotels, offer neither.".to_string();
                if reading.public_network {
                    detail.push_str(" Windows also treats a connected network as Public, which hides the router from Windows itself. In Settings > Network & internet, set the network profile to Private.");
                }
                problem(port, "Your router did not answer.", detail)
            }
            Failure::PortsTaken => problem(
                port,
                "The router has no free port to give.",
                format!("Other port forwards on the router use every outside port the check tried. Remove old forwards for UDP {port} in the router and check again."),
            ),
            Failure::SharedAddress => problem(
                port,
                "Friends cannot reach this connection.",
                "The router's outside address is private or shared by your Internet provider (carrier-grade NAT), or another router sits in front of yours. No router setting fixes this. Ask a friend to host, or use an overlay VPN such as Tailscale or ZeroTier and host with the script.".to_string(),
            ),
            Failure::Refused => problem(
                port,
                "The router refused to open the port.",
                "The router answered and said no, or stopped renewing the port. Check that UPnP or NAT-PMP is allowed in its settings and check again.".to_string(),
            ),
            Failure::None | Failure::Other => problem(
                port,
                "The router did not open the port.",
                "The check could not finish. Try again, or host with the script.".to_string(),
            ),
        },
    }
}

fn unavailable(port: u16, detail: &str) -> NetworkCheck {
    NetworkCheck {
        status: Status::Unavailable,
        port,
        summary: NO_CHECK.to_string(),
        detail: detail.to_string(),
        address: None,
        outside_port: None,
    }
}

fn failed(port: u16, message: String) -> NetworkCheck {
    NetworkCheck {
        status: Status::Error,
        port,
        summary: message,
        detail: String::new(),
        address: None,
        outside_port: None,
    }
}

pub fn report(port: u16, outcome: std::result::Result<Reading, Unusable>) -> NetworkCheck {
    match outcome {
        Ok(reading) => describe(port, &reading),
        Err(Unusable::NoCheck) => unavailable(
            port,
            "The rexglue.exe in this folder is older than the launcher expects. Update the game, or host with the script.",
        ),
        Err(Unusable::Error(message)) => failed(port, message),
    }
}

pub fn probe_command(folder: &GameFolder, port: u16) -> Command {
    let mut command = Command::new(folder.root().join(REXGLUE_EXE));
    command
        .args(["online-probe", "--json", "--port"])
        .arg(port.to_string())
        .args(["--timeout", &PROBE_TIMEOUT_SECS.to_string()])
        .current_dir(folder.root())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    command
}

fn drain<R: Read + Send + 'static>(pipe: Option<R>) -> std::thread::JoinHandle<(Vec<u8>, bool)> {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(pipe) = pipe {
            let _ = pipe.take(MAX_OUTPUT_BYTES + 1).read_to_end(&mut bytes);
        }
        let truncated = bytes.len() as u64 > MAX_OUTPUT_BYTES;
        bytes.truncate(MAX_OUTPUT_BYTES as usize);
        (bytes, truncated)
    })
}

fn run_capture(mut command: Command, limit: Duration) -> Result<Output> {
    let mut child = command
        .spawn()
        .map_err(|e| Error::io(format!("Cannot start {REXGLUE_EXE}"), e))?;
    let stdout = drain(child.stdout.take());
    let stderr = drain(child.stderr.take());
    let started = Instant::now();
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status.code(),
            Ok(None) if started.elapsed() >= limit => {
                let _ = child.kill();
                let _ = child.wait();
                break None;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(50)),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(Error::io(format!("Cannot wait for {REXGLUE_EXE}"), e));
            }
        }
    };
    let (stdout, stdout_truncated) = stdout.join().unwrap_or_default();
    let (stderr, _) = stderr.join().unwrap_or_default();
    Ok(Output { code: status, stdout_truncated, stdout, stderr })
}

/// The caller has already refused while the game runs or cannot be told apart.
pub fn run(folder: &GameFolder, port: u16) -> NetworkCheck {
    let exe = folder.root().join(REXGLUE_EXE);
    if fsguard::ensure_plain(folder.root(), &exe).is_err() || !exe.is_file() {
        return unavailable(
            port,
            "rexglue.exe was not found beside the launcher. Extract the whole game package into this folder.",
        );
    }
    let limit = Duration::from_secs(PROBE_TIMEOUT_SECS + KILL_GRACE_SECS);
    match run_capture(probe_command(folder, port), limit) {
        Ok(output) if output.code.is_none() && output.stdout.is_empty() => failed(
            port,
            "The network check did not finish and was stopped. Try again.".to_string(),
        ),
        Ok(output) => report(port, interpret(&output)),
        Err(e) => failed(port, e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn output(code: Option<i32>, stdout: &str, stderr: &str) -> Output {
        Output {
            code,
            stdout_truncated: false,
            stdout: stdout.as_bytes().to_vec(),
            stderr: stderr.as_bytes().to_vec(),
        }
    }

    fn json(state: &str, failure: &str, address: &str, port: u16, public: bool) -> String {
        format!(
            r#"{{"state":"{state}","failure":"{failure}","address":"{address}","port":{port},"public_network":{public}}}"#
        )
    }

    fn doc(text: &str) -> DocumentMut {
        text.parse().unwrap()
    }

    #[test]
    fn port_comes_from_a_plain_valid_integer() {
        assert_eq!(port_from_config(&doc("")), 30100);
        assert_eq!(port_from_config(&doc("online_host_port = 30200\n")), 30200);
        assert_eq!(port_from_config(&doc("online_host_port = 1\n")), 1);
        assert_eq!(port_from_config(&doc("online_host_port = 65535\n")), 65535);
        for bad in [
            "online_host_port = 0",
            "online_host_port = 65536",
            "online_host_port = -5",
            "online_host_port = \"30200\"",
            "online_host_port = 3.5",
            "online_host_port = true",
            "[online]\nhost_port = 30200",
            "[online_host_port]\nx = 1",
            "x = { online_host_port = 30200 }",
        ] {
            assert_eq!(port_from_config(&doc(bad)), 30100, "{bad}");
        }
    }

    #[test]
    fn open_result_with_exit_zero_is_read() {
        let out = output(Some(0), &(json("open", "none", "203.0.113.7", 30101, false) + "\n"), "");
        let reading = interpret(&out).unwrap();
        assert_eq!(reading.state, State::Open);
        let check = describe(30100, &reading);
        assert_eq!(check.status, Status::Open);
        assert_eq!(check.address.as_deref(), Some("203.0.113.7"));
        assert_eq!(check.outside_port, Some(30101));
        assert!(check.detail.contains("203.0.113.7"));
    }

    #[test]
    fn exit_codes_must_agree_with_the_state() {
        let cases = [
            ("open", "none", 0, true),
            ("failed", "refused", 1, true),
            ("failed", "none", 1, true),
            ("timeout", "none", 2, true),
            ("open", "none", 1, false),
            ("open", "none", 2, false),
            ("failed", "refused", 0, false),
            ("failed", "refused", 2, false),
            ("timeout", "none", 0, false),
            ("timeout", "none", 1, false),
            ("open", "refused", 0, false),
        ];
        for (state, failure, code, ok) in cases {
            let out = output(Some(code), &json(state, failure, "", 0, false), "");
            assert_eq!(interpret(&out).is_ok(), ok, "{state} {failure} {code}");
        }
        let killed = output(None, &json("open", "none", "1.2.3.4", 1, false), "");
        assert!(interpret(&killed).is_err());
    }

    #[test]
    fn every_failure_has_its_own_plain_text() {
        let mut seen = Vec::new();
        for failure in
            ["no_network", "no_discovery", "no_router", "ports_taken", "shared_address", "refused"]
        {
            let out = output(Some(1), &json("failed", failure, "", 0, false), "");
            let check = describe(30100, &interpret(&out).unwrap());
            assert_eq!(check.status, Status::Problem);
            assert!(!check.summary.is_empty() && !check.detail.is_empty());
            seen.push(check.summary);
        }
        seen.sort();
        seen.dedup();
        assert_eq!(seen.len(), 6);

        let shared = output(Some(1), &json("failed", "shared_address", "", 0, false), "");
        let text = describe(30100, &interpret(&shared).unwrap()).detail;
        assert!(text.contains("carrier-grade NAT"));

        let router = output(Some(1), &json("failed", "no_router", "", 0, true), "");
        assert!(describe(30100, &interpret(&router).unwrap()).detail.contains("Public"));
        let router = output(Some(1), &json("failed", "no_router", "", 0, false), "");
        assert!(!describe(30100, &interpret(&router).unwrap()).detail.contains("Public"));
    }

    #[test]
    fn an_unknown_failure_value_is_shown_generically() {
        let out = output(Some(1), &json("failed", "brand_new", "", 0, false), "");
        let check = describe(30100, &interpret(&out).unwrap());
        assert_eq!(check.status, Status::Problem);
        assert_eq!(check.summary, "The router did not open the port.");
    }

    #[test]
    fn timeout_is_a_problem_not_a_failure_cause() {
        let out = output(Some(2), &json("timeout", "none", "", 0, false), "");
        let check = describe(30100, &interpret(&out).unwrap());
        assert_eq!(check.status, Status::Problem);
        assert!(check.summary.contains("in time"));
    }

    #[test]
    fn an_older_rexglue_means_no_network_check() {
        let out = output(
            Some(109),
            "",
            "The following argument was not expected: online-probe\nRun with --help for more information.\n",
        );
        assert_eq!(interpret(&out), Err(Unusable::NoCheck));
        let check = report(30100, interpret(&out));
        assert_eq!(check.status, Status::Unavailable);
        assert_eq!(check.summary, "This game version has no network check.");
    }

    #[test]
    fn cli_parse_errors_from_an_sdk_without_the_command_mean_no_check() {
        let cases = [
            output(Some(106), "", ""),
            output(Some(106), "", "A subcommand is required\n"),
            output(Some(110), "", "A subcommand is required\n"),
            output(Some(109), "", "The following argument was not expected: online-probe\n"),
        ];
        for out in cases {
            assert_eq!(interpret(&out), Err(Unusable::NoCheck), "{:?}", out.code);
        }
        let other = output(Some(109), "", "The following argument was not expected: --timeout\n");
        assert!(matches!(interpret(&other), Err(Unusable::Error(_))));
        let with_json = output(Some(106), &json("open", "none", "", 0, false), "");
        assert!(matches!(interpret(&with_json), Err(Unusable::Error(_))));
    }

    #[test]
    fn output_beyond_the_capture_limit_is_rejected_not_parsed_as_a_prefix() {
        let mut out = output(Some(0), &json("open", "none", "1.2.3.4", 5, false), "");
        assert!(interpret(&out).is_ok());
        out.stdout_truncated = true;
        assert!(matches!(interpret(&out), Err(Unusable::Error(m)) if m.contains("more than expected")));
    }

    #[test]
    fn invalid_utf8_output_is_a_plain_error() {
        let mut out = output(Some(0), &json("open", "none", "", 0, false), "");
        out.stdout.splice(2..3, [0xFF]);
        assert!(matches!(interpret(&out), Err(Unusable::Error(m)) if m.contains("UTF-8")));
        let mut tail = output(Some(0), &json("open", "none", "", 0, false), "");
        tail.stdout.push(0xC3);
        assert!(matches!(interpret(&tail), Err(Unusable::Error(_))));
    }

    #[test]
    fn a_json_array_or_scalar_is_not_a_result() {
        for text in ["[]", "[{}]", "\"open\"", "1", "null"] {
            assert!(
                matches!(interpret(&output(Some(0), text, "")), Err(Unusable::Error(_))),
                "{text}"
            );
        }
        let wrapped = format!("[{}]", json("open", "none", "", 0, false));
        assert!(matches!(interpret(&output(Some(0), &wrapped, "")), Err(Unusable::Error(_))));
    }

    #[test]
    fn garbage_output_is_a_plain_error() {
        let cases = [
            output(Some(0), "", ""),
            output(Some(0), "hello", ""),
            output(Some(1), "[1,2]", ""),
            output(Some(0), "{}", ""),
            output(Some(109), "", "something else broke\n"),
            output(None, "", ""),
            output(Some(0), &json("open", "none", "", 0, false).replace("\"port\":0", "\"port\":\"x\""), ""),
            output(Some(0), &json("maybe", "none", "", 0, false), ""),
            output(Some(1), "{\"state\":\"failed\",\"failure\":\"refused\",\"address\":\"\",\"port\":70000,\"public_network\":false}", ""),
            output(Some(0), &(json("open", "none", "1.2.3.4", 5, false) + "\n" + &json("open", "none", "1.2.3.4", 5, false)), ""),
            output(Some(0), &("log line\n".to_string() + &json("open", "none", "1.2.3.4", 5, false)), ""),
        ];
        for out in cases {
            match interpret(&out) {
                Err(Unusable::Error(message)) => assert!(!message.is_empty()),
                other => panic!("{:?} gave {other:?}", String::from_utf8_lossy(&out.stdout)),
            }
        }
        let with_stderr = interpret(&output(Some(109), "", "boom\n")).unwrap_err();
        assert!(matches!(with_stderr, Unusable::Error(m) if m.contains("boom") && m.contains("109")));
        let check = report(30100, interpret(&output(Some(0), "hello", "")));
        assert_eq!(check.status, Status::Error);
    }

    #[test]
    fn probe_command_uses_json_the_port_and_the_game_folder() {
        let folder = GameFolder::new("C:/game");
        let command = probe_command(&folder, 30200);
        let args: Vec<_> = command.get_args().map(|a| a.to_string_lossy().into_owned()).collect();
        assert_eq!(args, ["online-probe", "--json", "--port", "30200", "--timeout", "20"]);
        assert_eq!(command.get_program(), Path::new("C:/game").join("rexglue.exe").as_os_str());
        assert_eq!(command.get_current_dir(), Some(Path::new("C:/game")));
    }

    #[test]
    fn a_missing_rexglue_is_unavailable_without_starting_anything() {
        let dir = tempfile::tempdir().unwrap();
        let check = run(&GameFolder::new(dir.path()), 30100);
        assert_eq!(check.status, Status::Unavailable);
        assert_eq!(check.summary, "This game version has no network check.");
    }
}
