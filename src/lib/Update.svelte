<script lang="ts">
  import { onMount } from 'svelte';
  import Dialog from './Dialog.svelte';
  import Icon from './Icon.svelte';
  import { toast } from './toast.svelte';
  import {
    api,
    errorText,
    type LauncherState,
    type UpdateInfo,
    type VerifyReport,
  } from './api';

  let {
    launcher,
    onchange,
    onavailable,
  }: {
    launcher: LauncherState;
    onchange: () => void;
    onavailable: (version: string | null) => void;
  } = $props();

  let info = $state<UpdateInfo | null>(null);
  let report = $state<VerifyReport | null>(null);
  let busy = $state(false);
  let progress = $state('');
  let checkError = $state('');
  let showProblems = $state(false);
  let showNotes = $state(false);

  const locked = $derived(launcher.running || launcher.runningUnknown);
  const restart = $derived(info?.restartNeeded ?? false);
  const problems = $derived(report ? [...report.missing, ...report.changed] : []);

  type Block = { kind: 'heading' | 'item' | 'text'; parts: { code: boolean; text: string }[] };

  // The notes use a small Markdown subset: **Heading** lines, - bullets and `code`.
  const notes = $derived.by((): Block[] =>
    (info?.notes ?? '')
      .split('\n')
      .map((line) => line.trim())
      .filter((line) => line !== '')
      .map((line) => {
        const heading = /^\*\*(.+)\*\*$/.exec(line);
        const kind = heading ? 'heading' : line.startsWith('- ') ? 'item' : 'text';
        const body = heading ? heading[1] : kind === 'item' ? line.slice(2) : line;
        const parts = body.split('`').map((text, i) => ({ code: i % 2 === 1, text }));
        return { kind, parts };
      }),
  );

  $effect(() => onavailable(info && !info.busy && !info.pending ? info.available : null));

  // `quiet` keeps the startup check from raising a toast over whatever page is open.
  async function run<T>(job: () => Promise<T>, quiet = false): Promise<T> {
    busy = true;
    progress = '';
    const timer = setInterval(async () => {
      try {
        progress = (await api.updateProgress()).text;
      } catch {}
    }, 400);
    try {
      return await job();
    } catch (e) {
      if (!quiet) toast(errorText(e), 'error');
      throw e;
    } finally {
      clearInterval(timer);
      busy = false;
      progress = '';
    }
  }

  async function refreshLocal() {
    try {
      const next = await api.updateStatus();
      if (!info || next.pending) {
        info = next;
      } else if (next.busy) {
        info = { ...info, busy: true, restartNeeded: next.restartNeeded };
      } else {
        info = {
          ...info,
          installed: next.installed,
          cannotUpdate: next.cannotUpdate,
          previous: next.previous,
          busy: false,
          pending: false,
          restartNeeded: next.restartNeeded,
          note: next.note ?? info.note,
        };
      }
    } catch {
      // The next refresh or check reports a lasting problem.
    }
  }

  async function check(quiet = false) {
    try {
      const next = await run(() => api.updateCheck(), quiet);
      info = { ...next, busy: false, restartNeeded: info?.restartNeeded ?? false };
      checkError = '';
    } catch (e) {
      checkError = errorText(e);
    }
  }

  async function finish(job: () => ReturnType<typeof api.updateApply>) {
    try {
      const outcome = await run(job);
      report = null;
      await refreshLocal();
      onchange();
      await check(true);
      toast(outcome.message);
    } catch {}
  }

  async function verify() {
    try {
      const next = await run(() => api.updateVerify());
      report = next;
      if (next.missing.length + next.changed.length === 0) {
        toast(`All ${next.checked} files are intact.`);
      }
    } catch {}
  }

  async function quietly(job: () => Promise<unknown>) {
    try {
      await run(job);
    } catch {}
  }

  onMount(() => {
    let alive = true;
    (async () => {
      await refreshLocal();
      // Another task, or an interrupted update that waits for the game to
      // close, holds the page back. Ask again until it is free.
      while (alive && (info?.busy || info?.pending)) {
        await new Promise((resolve) => setTimeout(resolve, info?.busy ? 1000 : 3000));
        if (alive) await refreshLocal();
      }
      if (alive && info && !info.cannotUpdate) await check(true);
    })();
    return () => {
      alive = false;
    };
  });
</script>


<div class="page">
  <header class="page-head">
    <p>Updates replace the release files only. Your saves, settings, added mods and game content stay.</p>
  </header>

  {#if locked}
    <p class="banner info"><Icon name="play" size={16} />Close ReRevved to update, revert or repair.</p>
  {/if}

  {#if !info || info.busy}
    <div class="card working"><span class="spinner"></span>Working...</div>
  {:else if info.pending}
    <p class="banner warn">
      <Icon name="alert" size={16} />
      An interrupted update will be finished when ReRevved is closed.
    </p>
    {#if info.note}<p class="hint">{info.note}</p>{/if}
  {:else if info.cannotUpdate}
    <p class="banner warn"><Icon name="alert" size={16} />{info.cannotUpdate}</p>
  {:else}
    <section class="card versions">
      <div class="tiles">
        <div class="tile">
          <span class="label">Installed</span>
          <strong>{info.installed}</strong>
        </div>
        <div class="tile" class:fresh={info.available}>
          <span class="label">
            Latest
            {#if info.available}<span class="tag">New</span>{/if}
          </span>
          {#if checkError && !info.latest}
            <strong class="failed" title={checkError}>Could Not Check</strong>
          {:else}
            <strong>{info.latest ?? 'Unknown'}</strong>
          {/if}
        </div>
      </div>
      {#if info.note}<p class="hint">{info.note}</p>{/if}
      <div class="row actions">
        {#if restart}
          <button class="primary" disabled={busy} onclick={() => quietly(api.restartLauncher)}>
            <Icon name="refresh" size={16} />
            Restart Launcher
          </button>
        {:else if busy}
          <span class="progress" aria-live="polite">
            <span class="spinner"></span>{progress || 'Working...'}
          </span>
        {:else if info.available}
          <button class="primary" disabled={locked} onclick={() => finish(api.updateApply)}>
            <Icon name="download" size={16} />
            Update to {info.available}
          </button>
        {:else if checkError}
          <span class="current failed-line" title={checkError}>
            <Icon name="alert" size={16} />The update check failed.
          </span>
        {:else}
          <span class="current"><Icon name="check" size={16} />You have the latest version.</span>
        {/if}
        <span class="spacer"></span>
        {#if notes.length > 0}
          <button class="ghost" onclick={() => (showNotes = true)} disabled={busy}>
            <Icon name="file" size={15} />
            What's New
          </button>
        {:else if info.notesUrl}
          <button class="ghost" onclick={() => quietly(api.openReleaseNotes)} disabled={busy}>
            <Icon name="external" size={15} />
            Release Notes
          </button>
        {/if}
        <button class="ghost" disabled={busy} onclick={() => check()}>
          <Icon name="refresh" size={15} />
          Check Again
        </button>
      </div>
    </section>

    <section class="card list">
      <div class="item">
        <Icon name="undo" size={18} />
        <div>
          <h3>Revert</h3>
          <p class="hint">
            {info.previous
              ? `Go back to ${info.previous}, the release before the last update.`
              : 'Available after an update.'}
          </p>
        </div>
        <button disabled={!info.previous || locked || busy} onclick={() => finish(api.updateRevert)}>
          {info.previous ? `Revert to ${info.previous}` : 'Revert'}
        </button>
      </div>
      <div class="item">
        <Icon name={problems.length > 0 ? 'wrench' : 'shield'} size={18} />
        <div>
          <h3>Check Files</h3>
          {#if report && problems.length > 0}
            <p class="hint">
              <span class="bad">
                {report.missing.length} missing, {report.changed.length} changed of {report.checked} files.
              </span>
              <button class="link" onclick={() => (showProblems = true)}>Show</button>
            </p>
          {:else if report}
            <p class="hint">All {report.checked} files are intact.</p>
          {:else}
            <p class="hint">Compare program files with this version's file list.</p>
          {/if}
        </div>
        {#if problems.length > 0}
          <button class="primary" disabled={locked || busy} onclick={() => finish(api.updateRepair)}>
            Repair
          </button>
        {:else}
          <button disabled={busy} onclick={verify}>Check Files</button>
        {/if}
      </div>
    </section>
  {/if}
</div>

{#if showNotes && info}
  <Dialog title="What's New in {info.latest}" onclose={() => (showNotes = false)} width={560}>
    <div class="notes-body selectable">
      {#each notes as block, i (i)}
        {#if block.kind === 'heading'}
          <h3>{#each block.parts as part, j (j)}{#if part.code}<code>{part.text}</code>{:else}{part.text}{/if}{/each}</h3>
        {:else}
          <p class:bullet={block.kind === 'item'}>{#each block.parts as part, j (j)}{#if part.code}<code>{part.text}</code>{:else}{part.text}{/if}{/each}</p>
        {/if}
      {/each}
    </div>
    {#if info.notesUrl}
      <p class="notes-link">
        <button class="link" onclick={() => quietly(api.openReleaseNotes)}>Full Release Notes on GitHub</button>
      </p>
    {/if}
  </Dialog>
{/if}

{#if showProblems && report}
  <Dialog title="Files to Repair" onclose={() => (showProblems = false)} width={480}>
    <p class="hint">Repair downloads this version and restores only these files.</p>
    <ul class="problem-list">
      {#each report.missing as path (path)}
        <li><code>{path}</code> missing</li>
      {/each}
      {#each report.changed as path (path)}
        <li><code>{path}</code> changed</li>
      {/each}
    </ul>
  </Dialog>
{/if}

<style>
  .working,
  .progress {
    display: flex;
    align-items: center;
    gap: 10px;
    color: var(--muted);
  }

  .progress {
    min-height: 36px;
    font-size: 13px;
  }

  .failed,
  .failed-line,
  .bad {
    color: var(--warn);
  }

  .failed {
    font-size: 18px;
  }

  .tiles {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  .tile {
    background: var(--glass-panel);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    padding: 12px 16px;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .tile.fresh {
    border-color: rgba(255, 204, 77, 0.45);
    background: linear-gradient(180deg, rgba(255, 204, 77, 0.1), rgba(255, 204, 77, 0.02));
  }

  .label {
    font-size: 12px;
    color: var(--muted);
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .tile strong {
    font-size: 24px;
    font-weight: 650;
    letter-spacing: -0.01em;
  }

  .tag {
    font-size: 10px;
    font-weight: 700;
    color: var(--gold-text);
    background: var(--gold);
    border-radius: 4px;
    padding: 1px 6px;
  }

  .versions .hint {
    margin-top: 10px;
  }

  .actions {
    margin-top: 16px;
  }

  .actions button {
    display: inline-flex;
    align-items: center;
    gap: 7px;
  }

  .current {
    display: inline-flex;
    align-items: center;
    gap: 7px;
    color: var(--ok);
  }

  .spacer {
    flex: 1;
  }

  .list {
    padding: 4px 20px;
  }

  .item {
    display: grid;
    grid-template-columns: 20px minmax(0, 1fr) auto;
    gap: 14px;
    align-items: center;
    padding: 14px 0;
    color: var(--muted);
  }

  .item + .item {
    border-top: 1px solid var(--line);
  }

  .item h3 {
    font-size: 14px;
    font-weight: 600;
    color: var(--text);
  }

  .notes-body {
    max-height: 340px;
    overflow: auto;
    display: flex;
    flex-direction: column;
    gap: 6px;
    font-size: 13px;
    color: var(--muted);
    padding-right: 6px;
  }

  .notes-body h3 {
    margin-top: 6px;
    font-size: 13px;
    font-weight: 600;
    color: var(--text);
  }

  .notes-body .bullet {
    position: relative;
    padding-left: 16px;
  }

  .notes-body .bullet::before {
    content: '';
    position: absolute;
    left: 3px;
    top: 0.6em;
    width: 5px;
    height: 5px;
    background: var(--gold);
  }

  .notes-link {
    margin-top: 14px;
    font-size: 13px;
  }

  .problem-list {
    margin: 10px 0 0;
    padding-left: 18px;
    max-height: 240px;
    overflow: auto;
    font-size: 12px;
  }
</style>
