<script lang="ts">
  import { api, errorText, LOG_LEVELS, type LauncherState, type Renderer } from './api';
  import icon from '../assets/icon.png';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';
  import Stepper from './Stepper.svelte';
  import { toast } from './toast.svelte';

  let {
    launcher,
    available,
    onchange,
    ongo,
  }: {
    launcher: LauncherState;
    available: string | null;
    onchange: () => void;
    ongo: () => void;
  } = $props();

  let busy = $state(false);
  let creating = $state(false);
  let newName = $state('');
  let copyDefault = $state(true);
  let inviteCode = $state('');
  let showOptions = $state(false);
  let logLevel = $state('');
  let renderer = $state<Renderer>('xenos');
  let nativeDiagnostics = $state(false);

  const nativeAvailable = $derived(launcher.nativeRenderingAvailable);
  const performanceVisible = $derived(['', 'trace', 'debug', 'info'].includes(logLevel));
  const optionsSet = $derived(logLevel !== '' || renderer === 'native');
  const blocked = $derived(!launcher.folder.gamePresent || launcher.running || busy);
  const profileChoices = $derived([
    { value: 'default', label: 'Default' },
    ...launcher.profiles.names.map((name) => ({ value: name, label: name })),
  ]);
  const levelChoices = [
    { value: '', label: 'Default' },
    ...LOG_LEVELS.map((level) => ({ value: level as string, label: level[0].toUpperCase() + level.slice(1) })),
  ];
  const codeKind = $derived.by(() => {
    const code = inviteCode.trim();
    if (/^rxr1-/i.test(code)) return 'friends';
    if (code.startsWith('rr1.')) return 'discord';
    return null;
  });

  $effect(() => {
    if (!nativeAvailable) renderer = 'xenos';
    if (renderer !== 'native' || !performanceVisible) nativeDiagnostics = false;
  });

  async function run(action: () => Promise<unknown>) {
    busy = true;
    try {
      await action();
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      busy = false;
    }
  }

  function launch(host: boolean, code: string | null) {
    return run(() =>
      api.launchGame({
        host,
        inviteCode: code,
        gameDataRoot: null,
        logLevel: logLevel || (nativeDiagnostics ? 'info' : null),
        renderer: renderer === 'native' ? 'native' : null,
        nativeDiagnostics: renderer === 'native' && nativeDiagnostics,
      }),
    );
  }

  function pickProfile(id: string) {
    return run(async () => {
      await api.selectProfile(id);
      onchange();
    });
  }

  function createProfile(event: Event) {
    event.preventDefault();
    return run(async () => {
      await api.createProfile(newName, copyDefault);
      newName = '';
      copyDefault = true;
      creating = false;
      onchange();
    });
  }

  function cancelCreate() {
    creating = false;
    newName = '';
  }
</script>

<div class="hero">
  <div class="top">
    <img class="emblem" src={icon} alt="" width="88" height="88" />
    <div>
      <h1>{launcher.running ? 'ReRevved Is Running' : launcher.folder.gamePresent ? 'Ready to Play' : 'Game Not Found'}</h1>
      <p class="version">
        {launcher.folder.version ? `Version ${launcher.folder.version}` : 'Unknown Version'}
      </p>
      {#if available}
        <button class="pill" onclick={ongo}>
          Version {available} Is Available
          <Icon name="chevron" size={14} />
        </button>
      {/if}
    </div>
  </div>

  <div class="bottom">
    {#if !launcher.folder.gamePresent}
      <p class="banner error">
        <Icon name="alert" size={16} />
        Place this launcher in the same folder as {launcher.windowsTools ? 'rerevved.exe' : 'rerevved'}.
      </p>
    {:else if launcher.running}
      <p class="banner info">
        <Icon name="play" size={16} />
        ReRevved is running. Close it to launch again or change settings.
      </p>
    {/if}
    {#if launcher.folder.manifestProblem}
      <p class="banner warn"><Icon name="alert" size={16} />{launcher.folder.manifestProblem}</p>
    {/if}

    <section class="panel">
      <div class="launch">
        <div class="profile">
          <span class="label">Profile</span>
          <div class="row">
            <div class="picker">
              <Stepper
                label="Profile"
                choices={profileChoices}
                value={launcher.profiles.selected}
                onchange={pickProfile}
                disabled={busy}
              />
            </div>
            <button
              class="square"
              title="New Profile"
              aria-label="New Profile"
              disabled={busy}
              onclick={() => (creating = true)}
            >
              <Icon name="plus" size={16} />
            </button>
          </div>
        </div>

        <div class="buttons">
          <button class="host" disabled={blocked} onclick={() => launch(true, null)}>
            <Icon name="users" size={17} />
            Host
          </button>
          <button class="primary play" disabled={blocked} onclick={() => launch(false, null)}>
            <Icon name="play" size={18} fill />
            Play
          </button>
        </div>
      </div>

      <form
        class="join"
        onsubmit={(e) => {
          e.preventDefault();
          launch(false, inviteCode);
        }}
      >
        <Icon name="link" size={16} />
        <div class="code">
          <input
            bind:value={inviteCode}
            placeholder="Paste a Friend's Invite Code"
            spellcheck="false"
            autocomplete="off"
            aria-label="Invite Code"
          />
          {#if codeKind === 'friends'}
            <span class="kind" title="Saved like F1 > Online > Invite Code, and used until you clear it there.">
              Friends' Code, Saved
            </span>
          {:else if codeKind === 'discord'}
            <span class="kind" title="Used for this launch only.">Discord Code</span>
          {/if}
        </div>
        <button type="submit" disabled={blocked || !inviteCode.trim()}>Join</button>
      </form>

      <div class="meta">
        <button class="ghost options" onclick={() => (showOptions = true)}>
          <Icon name="sliders" size={14} />
          Launch Options
          {#if optionsSet}<span class="set">On</span>{/if}
        </button>
      </div>

    </section>
  </div>
</div>

{#if creating}
  <Dialog title="New Profile" onclose={cancelCreate}>
    <form class="stack" onsubmit={createProfile}>
      <input
        bind:value={newName}
        placeholder="profile-name"
        maxlength="32"
        spellcheck="false"
        autocomplete="off"
        aria-label="Profile Name"
      />
      <p class="hint">Lowercase letters, digits, _ and -, up to 32 characters.</p>
      <label class="check">
        <input type="checkbox" bind:checked={copyDefault} disabled={busy} />
        Copy Settings and Saves from Default
      </label>
      <div class="row end">
        <button type="button" class="ghost" onclick={cancelCreate}>Cancel</button>
        <button type="submit" class="primary" disabled={busy || !newName}>Create</button>
      </div>
    </form>
  </Dialog>
{/if}

{#if showOptions}
  <Dialog title="Launch Options" onclose={() => (showOptions = false)} width={460}>
    <div class="stack">
      <div class="field">
        <span>Log Level</span>
        <div class="picker">
          <Stepper label="Log Level" choices={levelChoices} value={logLevel} onchange={(v: string) => (logLevel = v)} />
        </div>
      </div>
      {#if nativeAvailable}
        <label class="check">
          <input
            type="checkbox"
            checked={renderer === 'native'}
            onchange={(event) => (renderer = event.currentTarget.checked ? 'native' : 'xenos')}
          />
          Native Rendering (Experimental)
        </label>
        <label class="check">
          <input type="checkbox" bind:checked={nativeDiagnostics} disabled={renderer !== 'native' || !performanceVisible} />
          Detailed Native Logging
        </label>
        {#if renderer === 'native'}
          <p class="banner warn">
            Native Rendering uses Direct3D 12 through Plume. You may see missing graphics or stutters.
            {#if !performanceVisible}
              Choose Info, Debug or Trace to record performance.
            {:else}
              Detailed logging uses Info or more detail. After playing, export logs from Settings &gt; Logs.
            {/if}
          </p>
        {/if}
      {:else if launcher.windowsTools}
        <p class="hint">
          Native Rendering (Experimental) requires a game build with the native shader pack.
        </p>
      {/if}
      <div class="row end">
        <button class="primary" onclick={() => (showOptions = false)}>Done</button>
      </div>
    </div>
  </Dialog>
{/if}

<style>
  .hero {
    min-height: 100%;
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    gap: 20px;
    padding: 22px;
  }

  .top {
    display: flex;
    align-items: center;
    gap: 20px;
  }

  .emblem {
    border-radius: 14px;
    box-shadow: 0 6px 22px rgba(0, 0, 0, 0.45);
  }

  h1 {
    font-size: 24px;
    font-weight: 650;
  }

  .version {
    margin-top: 2px;
    color: var(--gold);
    font-weight: 600;
  }

  .pill {
    margin-top: 10px;
    display: inline-flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px 6px 10px;
    border-radius: 999px;
    background: rgba(255, 204, 77, 0.14);
    border: 1px solid rgba(255, 204, 77, 0.5);
    color: var(--gold-hi);
    font-size: 13px;
  }

  .pill:hover:not(:disabled) {
    background: rgba(255, 204, 77, 0.24);
    border-color: var(--gold);
  }

  .bottom {
    display: flex;
    flex-direction: column;
    gap: 10px;
  }

  .panel {
    background: var(--glass-card);
    border: 1px solid var(--line-strong);
    border-radius: var(--radius);
    padding: 18px 20px 12px;
  }

  .launch {
    display: flex;
    align-items: flex-end;
    justify-content: space-between;
    gap: 20px;
  }

  .profile {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .profile > .label {
    font-size: 13px;
    font-weight: 600;
    color: var(--muted);
  }

  .picker {
    width: 200px;
    background: var(--panel-2);
    border: 1px solid var(--line-strong);
  }

  .picker:hover {
    background: var(--select-fill);
    border-color: var(--select-line);
  }

  .field .picker {
    width: 100%;
  }

  .profile .row {
    flex-wrap: nowrap;
  }

  .square {
    padding: 8px 10px;
    display: grid;
    place-items: center;
  }

  .buttons {
    display: flex;
    gap: 10px;
    flex: none;
  }

  .buttons button {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 52px;
    border-radius: var(--radius);
    font-size: 15px;
  }

  .host {
    padding: 0 20px;
  }

  .play {
    padding: 0 40px;
    font-size: 18px !important;
    box-shadow: 0 4px 18px rgba(255, 214, 64, 0.25);
  }

  .join {
    margin-top: 16px;
    padding-top: 16px;
    border-top: 1px solid var(--line);
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--muted);
  }

  .code {
    flex: 1;
    position: relative;
    display: flex;
  }

  .code input {
    flex: 1;
    padding-right: 150px;
  }

  .kind {
    position: absolute;
    right: 8px;
    top: 50%;
    transform: translateY(-50%);
    padding: 2px 8px;
    font-size: 11.5px;
    font-weight: 600;
    background: var(--accent-fill);
    border: 1px solid var(--tab-active-border);
    color: var(--text);
  }

  .meta {
    margin-top: 8px;
    display: flex;
    align-items: center;
    justify-content: space-between;
  }

  .options {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    padding: 6px 8px 6px 4px;
    font-size: 13px;
  }

  .set {
    margin-left: 4px;
    padding: 0 6px;
    font-size: 11px;
    font-weight: 700;
    background: var(--gold);
    color: var(--gold-text);
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 12.5px;
    color: var(--muted);
  }

  .end {
    justify-content: flex-end;
    margin-top: 4px;
  }
</style>
