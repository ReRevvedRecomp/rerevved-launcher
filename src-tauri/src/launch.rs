use crate::error::{Error, Result};
use crate::profiles::{self, DEFAULT_PROFILE};

pub const LOG_LEVELS: [&str; 7] = ["trace", "debug", "info", "warn", "error", "critical", "off"];

const MAX_INVITE_LEN: usize = 1024;
const LIVE_PREFIX: &str = "rr1.";
const FRIENDS_PREFIX: &str = "rxr1-";

/// A Friends' Code is a saved setting, so the caller writes it to the config
/// and it is never passed as an argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invite {
    Live(String),
    Friends(String),
}

#[derive(Debug, Clone, Default)]
pub struct LaunchRequest {
    pub profile: String,
    pub host: bool,
    pub invite: Option<Invite>,
    pub copy_from_default: bool,
    pub game_data_root: Option<String>,
    pub log_level: Option<String>,
    pub renderer: Option<String>,
    pub native_diagnostics: bool,
}

pub fn classify_invite(raw: &str) -> Result<Invite> {
    let code = raw.trim();
    if code.is_empty() {
        return Err(Error::new("Enter an invite code."));
    }
    if code.len() > MAX_INVITE_LEN {
        return Err(Error::new("The invite code is too long."));
    }
    if code
        .chars()
        .any(|c| (c.is_control() && !c.is_whitespace()) || c == '"' || c == '\'')
    {
        return Err(Error::new(
            "The invite code must not contain quotes or control characters. Paste it again.",
        ));
    }
    if code.starts_with(LIVE_PREFIX) {
        if code.chars().any(char::is_whitespace) {
            return Err(Error::new("The invite code must not contain spaces. Paste it again."));
        }
        return Ok(Invite::Live(code.to_string()));
    }
    let compact: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    let has_prefix = compact
        .get(..FRIENDS_PREFIX.len())
        .is_some_and(|p| p.eq_ignore_ascii_case(FRIENDS_PREFIX));
    if has_prefix && compact.len() > FRIENDS_PREFIX.len() {
        Ok(Invite::Friends(compact))
    } else {
        Err(Error::new("That is not an invite code."))
    }
}

fn content_root_argument(path: &str) -> Result<String> {
    if path.chars().any(|c| c.is_control() || c == '"') {
        return Err(Error::new("The game folder path contains unsupported characters."));
    }
    Ok(format!("--game_data_root={path}"))
}

/// Only options for this launch become arguments. The game keeps the arguments
/// of a Discord join or Host Game relaunch, so a saved setting passed here would
/// override F1 from then on.
pub fn build_args(request: &LaunchRequest) -> Result<Vec<String>> {
    if request.host && request.invite.is_some() {
        return Err(Error::new("Host a game or join with a code, not both."));
    }
    let mut args = Vec::new();
    if request.profile != DEFAULT_PROFILE {
        profiles::validate_id(&request.profile)?;
        args.push(format!("--profile={}", request.profile));
        if request.copy_from_default {
            args.push("--profile_copy_from_default=true".to_string());
        }
    }
    if let Some(root) = request.game_data_root.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        args.push(content_root_argument(root)?);
    }
    if let Some(level) = request.log_level.as_deref().filter(|s| !s.is_empty()) {
        if !LOG_LEVELS.contains(&level) {
            return Err(Error::new(format!("\"{level}\" is not a log level.")));
        }
        args.push(format!("--log_level={level}"));
    }
    let native = match request.renderer.as_deref() {
        None | Some("xenos") => false,
        Some("native") => {
            #[cfg(not(windows))]
            return Err(Error::new("Native Rendering is supported only on Windows."));
            #[cfg(windows)]
            true
        }
        Some(renderer) => return Err(Error::new(format!("\"{renderer}\" is not a renderer."))),
    };
    if native {
        args.push("--renderer=native".to_string());
        if request.native_diagnostics {
            args.push("--native_diagnostics=true".to_string());
        }
    }
    if request.host {
        args.push("--online_host=true".to_string());
        args.push("--live_sessions=true".to_string());
    }
    if let Some(Invite::Live(code)) = &request.invite {
        args.push(format!("--live_invite={code}"));
    }
    Ok(args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::curated_keys;

    #[test]
    fn copy_flag_follows_a_named_profile_only() {
        let named = LaunchRequest {
            profile: "alpha".to_string(),
            copy_from_default: true,
            ..Default::default()
        };
        assert_eq!(
            build_args(&named).unwrap(),
            ["--profile=alpha", "--profile_copy_from_default=true"]
        );
        let default = LaunchRequest {
            profile: DEFAULT_PROFILE.to_string(),
            copy_from_default: true,
            ..Default::default()
        };
        assert!(build_args(&default).unwrap().is_empty());
    }

    fn request() -> LaunchRequest {
        LaunchRequest { profile: DEFAULT_PROFILE.to_string(), ..Default::default() }
    }

    fn live(code: &str) -> Option<Invite> {
        Some(Invite::Live(code.to_string()))
    }

    #[test]
    fn plain_launch_has_no_arguments() {
        assert_eq!(build_args(&request()).unwrap(), Vec::<String>::new());
    }

    #[cfg(windows)]
    #[test]
    fn native_renderer_and_diagnostics_are_per_launch_arguments() {
        let args = build_args(&LaunchRequest {
            renderer: Some("native".into()),
            native_diagnostics: true,
            ..request()
        })
        .unwrap();
        assert_eq!(args, ["--renderer=native", "--native_diagnostics=true"]);
    }

    #[cfg(windows)]
    #[test]
    fn native_renderer_is_kept_for_host_and_live_join() {
        let host = build_args(&LaunchRequest {
            renderer: Some("native".into()),
            host: true,
            ..request()
        })
        .unwrap();
        assert_eq!(host, ["--renderer=native", "--online_host=true", "--live_sessions=true"]);

        let join = build_args(&LaunchRequest {
            renderer: Some("native".into()),
            invite: live("rr1.abc"),
            ..request()
        })
        .unwrap();
        assert_eq!(join, ["--renderer=native", "--live_invite=rr1.abc"]);
    }

    #[cfg(not(windows))]
    #[test]
    fn native_renderer_is_refused_on_flat_unix_releases() {
        let err = build_args(&LaunchRequest {
            renderer: Some("native".into()),
            ..request()
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "Native Rendering is supported only on Windows.");
    }

    #[test]
    fn xenos_default_omits_renderer_and_diagnostics() {
        let args = build_args(&LaunchRequest {
            renderer: Some("xenos".into()),
            native_diagnostics: true,
            ..request()
        })
        .unwrap();
        assert!(args.is_empty(), "{args:?}");
    }

    #[test]
    fn unknown_renderer_is_refused() {
        let err = build_args(&LaunchRequest {
            renderer: Some("vulkan".into()),
            ..request()
        })
        .unwrap_err();
        assert_eq!(err.to_string(), "\"vulkan\" is not a renderer.");
    }

    #[test]
    fn named_profile_adds_profile_argument() {
        let args = build_args(&LaunchRequest { profile: "alpha".into(), ..request() }).unwrap();
        assert_eq!(args, ["--profile=alpha"]);
    }

    #[test]
    fn invalid_profile_is_refused() {
        assert!(build_args(&LaunchRequest { profile: "Bad Name".into(), ..request() }).is_err());
    }

    #[test]
    fn host_adds_exactly_the_in_game_button_arguments() {
        let args = build_args(&LaunchRequest { host: true, ..request() }).unwrap();
        assert_eq!(args, ["--online_host=true", "--live_sessions=true"]);
    }

    #[test]
    fn live_code_becomes_exactly_live_invite() {
        let invite = classify_invite("  rr1.abc_DEF-123.xyz \n").unwrap();
        assert_eq!(invite, Invite::Live("rr1.abc_DEF-123.xyz".to_string()));
        let args = build_args(&LaunchRequest { invite: Some(invite), ..request() }).unwrap();
        assert_eq!(args, ["--live_invite=rr1.abc_DEF-123.xyz"]);
    }

    #[test]
    fn friends_code_is_never_an_argument() {
        let invite = classify_invite(" RXR1-ABCD EFGH\n-1234 ").unwrap();
        assert_eq!(invite, Invite::Friends("RXR1-ABCDEFGH-1234".to_string()));
        assert_eq!(
            classify_invite("rxr1-abc").unwrap(),
            Invite::Friends("rxr1-abc".to_string())
        );
        let args = build_args(&LaunchRequest { invite: Some(invite), ..request() }).unwrap();
        assert!(args.is_empty(), "{args:?}");
    }

    #[test]
    fn unknown_or_malformed_codes_are_rejected() {
        for code in ["", "   ", "abc", "RXR1-", "rxr1", "RR1.abc", "xrr1.abc", "http://x"] {
            assert!(classify_invite(code).is_err(), "{code:?}");
        }
        assert_eq!(
            classify_invite("hello").unwrap_err().to_string(),
            "That is not an invite code."
        );
        for code in ["rr1.a b", "rr1.a\tb", "RXR1-\"abc", "RXR1-'abc", "rr1.a\u{0}b"] {
            assert!(classify_invite(code).is_err(), "{code:?}");
        }
        assert!(classify_invite(&format!("RXR1-{}", "a".repeat(1025))).is_err());
    }

    #[test]
    fn host_and_invite_together_are_refused() {
        let r = LaunchRequest { host: true, invite: live("rr1.abc"), ..request() };
        assert!(build_args(&r).is_err());
        let r = LaunchRequest {
            host: true,
            invite: Some(Invite::Friends("RXR1-abc".into())),
            ..request()
        };
        assert!(build_args(&r).is_err());
    }

    #[test]
    fn content_root_and_log_level() {
        let args = build_args(&LaunchRequest {
            game_data_root: Some(" D:\\Games\\CivRev ".into()),
            log_level: Some("debug".into()),
            ..request()
        })
        .unwrap();
        assert_eq!(args, ["--game_data_root=D:\\Games\\CivRev", "--log_level=debug"]);

        let blank = LaunchRequest {
            game_data_root: Some("  ".into()),
            log_level: Some(String::new()),
            ..request()
        };
        assert_eq!(build_args(&blank).unwrap(), Vec::<String>::new());
    }

    #[test]
    fn unknown_log_level_and_quoted_path_are_refused() {
        assert!(build_args(&LaunchRequest { log_level: Some("verbose".into()), ..request() }).is_err());
        assert!(build_args(&LaunchRequest { game_data_root: Some("D:\\a\"b".into()), ..request() }).is_err());
    }

    #[test]
    fn never_emits_a_curated_setting_or_the_saved_invite() {
        let everything = LaunchRequest {
            profile: "alpha".into(),
            host: true,
            invite: None,
            copy_from_default: true,
            game_data_root: Some("D:\\Games\\CivRev".into()),
            log_level: Some("warn".into()),
            renderer: None,
            native_diagnostics: false,
        };
        let live_join = LaunchRequest {
            host: false,
            invite: live("rr1.abc"),
            ..everything.clone()
        };
        let friends_join = LaunchRequest {
            host: false,
            invite: Some(Invite::Friends("RXR1-abc".into())),
            ..everything.clone()
        };
        for args in [
            build_args(&everything).unwrap(),
            build_args(&live_join).unwrap(),
            build_args(&friends_join).unwrap(),
        ] {
            for key in curated_keys().chain(["system_link_invite"]) {
                let prefix = format!("--{key}");
                assert!(args.iter().all(|a| !a.starts_with(&prefix)), "{key} in {args:?}");
            }
        }
    }
}
