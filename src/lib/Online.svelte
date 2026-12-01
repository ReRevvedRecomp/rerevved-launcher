<script lang="ts">
  import Icon from './Icon.svelte';
  import { toast } from './toast.svelte';
  import { api, errorText, type NetworkCheck } from './api';

  let { running, unknown }: { running: boolean; unknown: boolean } = $props();

  let result = $state<NetworkCheck | null>(null);
  let checking = $state(false);
  let starting = $state(false);

  const blocked = $derived(running || unknown || checking || starting);

  async function check() {
    checking = true;
    try {
      result = await api.checkNetwork();
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      checking = false;
    }
  }

  async function host(manual: boolean) {
    starting = true;
    try {
      await api.hostWithScript(manual);
    } catch (e) {
      toast(errorText(e), 'error');
      starting = false;
    }
  }
</script>

<div class="page">
  {#if running}
    <p class="banner info">
      <Icon name="play" size={16} />ReRevved is running. Close it to check the network or host with
      a script.
    </p>
  {:else if unknown}
    <p class="banner warn">
      <Icon name="alert" size={16} />
      The launcher cannot tell whether ReRevved is running. Close other copies of ReRevved first.
    </p>
  {/if}

  <section class="card">
    <h2 class="rule-heading"><span>Network Check</span></h2>
    <p class="hint">
      Tests whether friends can reach your port. Close any host script window first.
    </p>
    <div class="result {checking ? 'idle' : (result?.status ?? 'idle')}" aria-live="polite">
      <span class="badge">
        {#if checking}
          <span class="spinner"></span>
        {:else}
          <Icon name={!result ? 'globe' : result.status === 'open' ? 'check' : 'alert'} size={18} />
        {/if}
      </span>
      <div>
        {#if checking}
          <p class="summary">Checking...</p>
          <p class="hint">This takes up to 20 seconds.</p>
        {:else if result}
          <p class="summary">{result.summary}</p>
          {#if result.detail}<p class="hint">{result.detail}</p>{/if}
          {#if result.address}
            <p class="hint">
              Outside Address <code>{result.address}</code>{#if result.outsidePort}, Port
                <code>{result.outsidePort}</code>{/if}
            </p>
          {/if}
        {:else}
          <p class="summary">Not Checked Yet</p>
          <p class="hint">Run the check before you host a game for friends.</p>
        {/if}
      </div>
      <button class="primary" disabled={blocked} onclick={check}>
        <Icon name="globe" size={16} />{result ? 'Check Again' : 'Check Network'}
      </button>
    </div>
  </section>

  <section class="card list">
    <h2 class="rule-heading"><span>Host Without an Open Port</span></h2>
    <p class="hint">If the check fails, host with a script. Keep its window open while you play.</p>
    <div class="item">
      <Icon name="terminal" size={18} />
      <div>
        <h3>Host with Script</h3>
        <p class="hint">Retries the router, makes invite codes, then starts the server and ReRevved.</p>
      </div>
      <button disabled={blocked} onclick={() => host(false)}>Start</button>
    </div>
    <div class="item">
      <Icon name="shield" size={18} />
      <div>
        <h3>Forwarded Port or VPN</h3>
        <p class="hint">Asks for your address and port, then runs only the server. Paste its code into ReRevved.</p>
      </div>
      <button disabled={blocked} onclick={() => host(true)}>Start</button>
    </div>
  </section>
</div>

<style>
  .card {
    padding: 12px 18px;
  }

  h2 + .hint {
    margin: 0 0 10px;
  }

  .result button {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }

  .result {
    min-height: 68px;
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr) auto;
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

  .badge {
    width: 34px;
    height: 34px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--warn-bg);
    color: var(--warn);
  }

  .result.idle .badge {
    background: var(--panel-2);
    color: var(--muted);
  }

  .result.open .badge {
    background: rgba(95, 211, 154, 0.12);
    color: var(--ok);
  }

  .result.error .badge,
  .result.unavailable .badge {
    background: var(--danger-bg);
    color: var(--danger);
  }

  .summary {
    font-weight: 600;
  }

  .list {
    padding-bottom: 4px;
  }

  .list > .hint {
    margin: 0 0 2px;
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

  .item h3 {
    font-size: 14px;
    font-weight: 600;
    color: var(--text);
  }

  .item .hint {
    margin-top: 2px;
  }
</style>
