<script lang="ts">
  import Icon from './Icon.svelte';
  import { toast } from './toast.svelte';
  import { api, errorText, type LogsView } from './api';

  let { running, unknown }: { running: boolean; unknown: boolean } = $props();

  let view = $state<LogsView | null>(null);
  let busy = $state(false);

  let lastRunError = $state('');
  let requestCounter = 0;

  // Only the newest request may update the card, so slower, older answers are dropped.
  async function loadLastRun() {
    const request = ++requestCounter;
    try {
      const next = await api.getLastRun();
      if (request !== requestCounter) return;
      view = next;
      lastRunError = '';
    } catch (e) {
      if (request !== requestCounter) return;
      view = null;
      lastRunError = errorText(e);
    }
  }

  $effect(() => {
    void running;
    void unknown;
    loadLastRun();
  });

  async function exportLogs() {
    busy = true;
    try {
      const exported = await api.exportLogs();
      toast(`Saved ${exported.files} ${exported.files === 1 ? 'log' : 'logs'} and opened Explorer.`);
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      busy = false;
    }
  }
</script>

<div class="page">
  <section class="card">
    <h2 class="rule-heading"><span>Last Run</span></h2>
    {#if lastRunError}
      <p class="banner error" role="alert"><Icon name="alert" size={16} />{lastRunError}</p>
    {:else}
      {@const lastRun = view?.lastRun}
      <div class="result {lastRun?.status ?? 'none'}">
        <span class="badge">
          <Icon
            name={!lastRun
              ? 'file'
              : lastRun.status === 'normal'
                ? 'check'
                : lastRun.status === 'running'
                  ? 'play'
                  : 'alert'}
            size={18}
          />
        </span>
        <div>
          {#if lastRun}
            <p class="summary">{lastRun.text}</p>
            {#if lastRun.log}<p class="hint path selectable" title={lastRun.log}>{lastRun.log}</p>{/if}
          {:else}
            <p class="summary">No Log Yet</p>
            <p class="hint">The game writes one each time it starts.</p>
          {/if}
        </div>
      </div>
    {/if}
  </section>

  <section class="card list">
    <h2 class="rule-heading"><span>Share Logs</span></h2>
    <div class="item">
      <Icon name="folder" size={18} />
      <div>
        <h3>Export Logs</h3>
        <p class="hint">
          Zips the selected profile's newest three logs into <code>log-export</code> beside the
          launcher. Settings, saves and screenshots are not included.
        </p>
      </div>
      <button class="primary" disabled={busy} onclick={exportLogs}>Export</button>
    </div>
    <div class="item" class:warn={view && !view.redacted}>
      <Icon name={view && !view.redacted ? 'alert' : 'shield'} size={18} />
      <div>
        {#if view && !view.redacted}
          <h3>User Name May Appear</h3>
          <p class="hint">
            This profile may write your Windows user name into its logs, because
            log_redact_user_folder is not a plain true or could not be read. Check the files before
            you share them.
          </p>
        {:else}
          <h3>User Name Hidden</h3>
          <p class="hint">
            Logs normally hide your Windows user name. Older logs written with that setting off may
            not, so check before sharing.
          </p>
        {/if}
      </div>
    </div>
  </section>
</div>

<style>
  .card {
    padding: 12px 18px;
  }

  .result {
    min-height: 68px;
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr);
    align-items: center;
    gap: 12px;
    padding: 10px 12px;
    border-radius: var(--radius);
    background: var(--panel-2);
    border: 1px solid var(--line);
  }

  .result p + p {
    margin-top: 4px;
  }

  .summary {
    font-weight: 600;
  }

  .badge {
    width: 34px;
    height: 34px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--warn-bg);
    color: var(--warn);
  }

  .result.none .badge,
  .result.unknown .badge {
    background: var(--sunken);
    color: var(--muted);
  }

  .result.normal .badge {
    background: rgba(95, 211, 154, 0.12);
    color: var(--ok);
  }

  .result.running .badge {
    background: var(--accent-soft);
    color: var(--accent);
  }

  .list {
    padding-bottom: 4px;
  }

  .item {
    display: grid;
    grid-template-columns: 20px minmax(0, 1fr) auto;
    gap: 14px;
    align-items: center;
    padding: 10px 0;
    color: var(--muted);
  }

  .item + .item {
    border-top: 1px solid var(--line);
  }

  .item.warn {
    color: var(--warn);
  }

  .item h3 {
    font-size: 14px;
    font-weight: 600;
    color: var(--text);
  }

  .item .hint {
    margin-top: 2px;
  }
</style>
