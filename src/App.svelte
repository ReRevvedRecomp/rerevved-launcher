<script lang="ts">
  import { onMount } from 'svelte';
  import wordmark from './assets/wordmark.png';
  import { api, errorText, type LauncherState } from './lib/api';
  import Logs from './lib/Logs.svelte';
  import Online from './lib/Online.svelte';
  import Play from './lib/Play.svelte';
  import Settings from './lib/Settings.svelte';
  import Toasts from './lib/Toasts.svelte';
  import Update from './lib/Update.svelte';

  type Tab = 'play' | 'settings';
  type Section = 'game' | 'online' | 'updates' | 'logs';

  const tabs: { id: Tab; label: string }[] = [
    { id: 'play', label: 'Play' },
    { id: 'settings', label: 'Settings' },
  ];
  const sections: { id: Section; label: string }[] = [
    { id: 'game', label: 'Game' },
    { id: 'online', label: 'Online' },
    { id: 'updates', label: 'Updates' },
    { id: 'logs', label: 'Logs' },
  ];

  let tab = $state<Tab>('play');
  let section = $state<Section>('game');
  const showUpdates = $derived(tab === 'settings' && section === 'updates');
  let launcher = $state<LauncherState | null>(null);
  const visibleSections = $derived(sections.filter((s) => s.id !== 'online' || launcher?.windowsTools));
  let loadError = $state('');
  let available = $state<string | null>(null);

  async function refresh() {
    try {
      launcher = await api.getState();
      loadError = '';
    } catch (e) {
      loadError = errorText(e);
    }
  }

  onMount(() => {
    refresh();
    const timer = setInterval(refresh, 3000);
    return () => clearInterval(timer);
  });
</script>

<div class="shell">
  <!-- svelte-ignore a11y_no_static_element_interactions -->
  <header
    class="title-band"
    onmousedown={(e) => {
      if (e.button === 0 && e.target === e.currentTarget) api.windowStartDrag();
    }}
  >
    <img class="wordmark" src={wordmark} alt="ReRevved" width="192" height="24" draggable="false" />
    <div class="window-buttons">
      <button aria-label="Minimize" onclick={() => api.windowMinimize()}>
        <svg width="10" height="10" viewBox="0 0 10 10"><path d="M0 5.5h10" /></svg>
      </button>
      <button class="close" aria-label="Close" onclick={() => api.windowClose()}>
        <svg width="10" height="10" viewBox="0 0 10 10"><path d="M0 0l10 10M10 0L0 10" /></svg>
      </button>
    </div>
  </header>

  <nav class="tab-band">
    {#each tabs as t (t.id)}
      <button
        class="tab"
        aria-current={tab === t.id ? 'page' : undefined}
        onclick={() => (tab = t.id)}
      >
        {t.label}
        {#if t.id === 'settings' && available}<span class="badge" title="Update Available">1</span>{/if}
      </button>
    {/each}
  </nav>

  <div class="stage">
    <div class="frame">
      {#if tab === 'settings'}
        <nav class="strip sections">
          {#each visibleSections as s (s.id)}
            <button
              class="section"
              aria-current={section === s.id ? 'page' : undefined}
              onclick={() => (section = s.id)}
            >
              {s.label}
              {#if s.id === 'updates' && available}<span class="badge" title="Update Available">1</span>{/if}
            </button>
          {/each}
        </nav>
      {:else}
        <div class="strip"></div>
      {/if}
      <main class="panel">
        {#if loadError}
          <div class="page"><p class="banner error">{loadError}</p></div>
        {:else if !launcher}
          <div class="page"><p class="muted">Loading...</p></div>
        {:else}
          {#if tab === 'play'}
            <Play
              {launcher}
              {available}
              onchange={refresh}
              ongo={() => {
                tab = 'settings';
                section = 'updates';
              }}
            />
          {:else if section === 'game'}
            <Settings running={launcher.running} unknown={launcher.runningUnknown} />
          {:else if section === 'online'}
            <Online running={launcher.running} unknown={launcher.runningUnknown} />
          {:else if section === 'logs'}
            <Logs running={launcher.running} unknown={launcher.runningUnknown} />
          {/if}
          <!-- Stays mounted so the startup update check runs whatever page is open. -->
          <div hidden={!showUpdates}>
            <Update {launcher} onchange={refresh} onavailable={(v: string | null) => (available = v)} />
          </div>
        {/if}
      </main>
    </div>
  </div>

  <Toasts />
</div>

<style>
  .shell {
    display: grid;
    grid-template-rows: 48px 52px minmax(0, 1fr);
    height: 100%;
  }

  .title-band {
    display: flex;
    align-items: stretch;
    padding-left: 14px;
    background: var(--title-band);
    border-bottom: 1px solid var(--title-line);
  }

  .wordmark {
    height: 24px;
    width: auto;
    align-self: center;
    pointer-events: none;
  }

  .window-buttons {
    margin-left: auto;
    display: flex;
  }

  .window-buttons button {
    width: 46px;
    height: 47px;
    padding: 0;
    display: grid;
    place-items: center;
    background: transparent;
    border: none;
    border-radius: 0;
    color: rgb(219, 230, 250);
  }

  .window-buttons button:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.11);
    border: none;
  }

  .window-buttons button.close:hover:not(:disabled) {
    background: rgb(196, 43, 28);
  }

  .window-buttons svg {
    fill: none;
    stroke: currentColor;
    stroke-width: 1;
    shape-rendering: crispEdges;
  }

  .tab-band {
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 4px;
    background: linear-gradient(180deg, var(--tab-top), var(--tab-foot));
    border-bottom: 1px solid var(--tab-line);
  }

  .tab {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 16px;
    background: transparent;
    border: 1px solid transparent;
    border-radius: 0;
    color: var(--tab-text);
    font-size: 15px;
    font-weight: 500;
  }

  .tab:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.07);
    border-color: transparent;
    color: var(--text);
  }

  .tab[aria-current='page'],
  .tab[aria-current='page']:hover {
    background: var(--select-fill);
    border-color: var(--select-line);
    color: var(--text);
  }

  .badge {
    min-width: 18px;
    height: 18px;
    padding: 0 6px;
    border-radius: 9px;
    background: var(--gold);
    color: var(--gold-text);
    font-size: 11px;
    font-weight: 700;
    display: grid;
    place-items: center;
  }

  /* Tools backdrop: dark edges, lighter centre, a faint 64px grid. */
  .stage {
    min-height: 0;
    padding: 16px;
    display: flex;
    justify-content: center;
    background-image:
      linear-gradient(rgba(120, 170, 240, 0.04) 1px, transparent 1px),
      linear-gradient(90deg, rgba(120, 170, 240, 0.04) 1px, transparent 1px),
      linear-gradient(180deg, var(--bg), var(--back-centre) 50%, var(--bg));
    background-size:
      64px 64px,
      64px 64px,
      100% 100%;
  }

  /* The game's Options frame: dark cap, near-black edge with a light inner line. */
  .frame {
    width: 100%;
    max-width: 820px;
    min-height: 0;
    display: flex;
    flex-direction: column;
    padding: 1px;
    background: linear-gradient(180deg, rgba(29, 49, 118, 0.4), rgba(39, 63, 127, 0.4));
    border: 2px solid var(--frame-outer);
    box-shadow: inset 0 0 0 1px var(--frame-inner);
  }

  .strip {
    flex: none;
    height: 8px;
    background: var(--frame-strip);
    border-bottom: 1px solid var(--frame-outer);
  }

  /* Settings sections sit in the frame's top strip, as the game's Options tabs do. */
  .sections {
    height: 40px;
    display: flex;
    justify-content: center;
    align-items: center;
    gap: 4px;
  }

  .section {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 30px;
    padding: 0 18px;
    background: transparent;
    border: 1px solid transparent;
    border-radius: 0;
    color: var(--value);
    opacity: 0.8;
    font-size: 14px;
  }

  .section:hover:not(:disabled) {
    background: transparent;
    border-color: transparent;
    color: var(--text);
    opacity: 1;
  }

  .section[aria-current='page'],
  .section[aria-current='page']:hover {
    background: var(--select-fill);
    border-color: var(--select-line);
    color: var(--text);
    opacity: 1;
  }

  .panel {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }
</style>
