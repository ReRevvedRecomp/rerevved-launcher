<script lang="ts">
  import Icon from './Icon.svelte';
  import Stepper from './Stepper.svelte';
  import { toast } from './toast.svelte';
  import { api, errorText, type SettingItem, type SettingsState, type SettingValue } from './api';

  let { running, unknown }: { running: boolean; unknown: boolean } = $props();

  let loaded = $state<SettingsState | null>(null);
  let draft = $state<Record<string, SettingValue>>({});
  let error = $state('');
  let busy = $state(false);

  const changes = $derived.by(() => {
    const result: Record<string, SettingValue> = {};
    for (const item of loaded?.items ?? []) {
      if (draft[item.key] !== item.value) result[item.key] = draft[item.key];
    }
    return result;
  });
  const dirty = $derived(Object.keys(changes).length > 0);
  const onOff = [
    { value: false, label: 'Off' },
    { value: true, label: 'On' },
  ];
  const gameKeys = new Set(['game_language', 'button_icons', 'skip_intro_movie']);
  const displayItems = $derived((loaded?.items ?? []).filter((i) => !gameKeys.has(i.key)));
  const gameItems = $derived((loaded?.items ?? []).filter((i) => gameKeys.has(i.key)));
  // The game renders 4:3 from 640x480 and relabels Render Resolution to match.
  const narrowScale = [
    { value: '0', label: 'Auto' },
    { value: '1', label: '640x480' },
    { value: '2', label: '1280x960' },
    { value: '3', label: '1920x1440' },
  ];

  function choicesFor(item: SettingItem) {
    if (typeof item.default === 'boolean') return onOff;
    if (item.key === 'resolution_scale' && draft.display_aspect === '4:3') return narrowScale;
    return item.choices;
  }
  const locked = $derived(running || unknown || busy);

  function adopt(next: SettingsState) {
    loaded = next;
    draft = Object.fromEntries(next.items.map((item) => [item.key, item.value]));
  }

  async function load() {
    try {
      adopt(await api.getSettings());
      error = '';
    } catch (e) {
      error = errorText(e);
    }
  }

  // Reload on open and whenever the game closes, since it rewrites the file on exit.
  $effect(() => {
    void running;
    void unknown;
    load();
  });

  async function save() {
    busy = true;
    try {
      adopt(await api.saveSettings(loaded!.profile, changes));
      toast('Saved. Applies the next time ReRevved starts.');
    } catch (e) {
      toast(errorText(e), 'error');
    } finally {
      busy = false;
    }
  }
</script>

<div class="page">
  {#if running}
    <p class="banner info">
      <Icon name="play" size={16} />ReRevved is running. Close it to edit these settings.
    </p>
  {:else if unknown}
    <p class="banner warn">
      <Icon name="alert" size={16} />
      The launcher cannot tell whether ReRevved is running, so settings cannot be changed. Close
      the game and wait a moment.
    </p>
  {/if}
  {#if error}
    <p class="banner error" role="alert"><Icon name="alert" size={16} />{error}</p>
  {/if}

  {#if loaded}
    {#snippet group(title: string, items: SettingItem[])}
      <section class="card">
        <h2 class="rule-heading"><span>{title}</span></h2>
        {#each items as item (item.key)}
          <div class="setting">
            <span class="name">{item.label}</span>
            {#if !item.editable}
              <span class="locked">
                {#if item.raw}<code>{item.raw}</code>{/if}
                <span class="hint">{item.note}</span>
              </span>
            {:else}
              <Stepper
                label={item.label}
                disabled={locked}
                value={draft[item.key]}
                choices={choicesFor(item)}
                onchange={(v: SettingValue) => (draft[item.key] = v)}
              />
            {/if}
          </div>
        {/each}
      </section>
    {/snippet}

    <div class="groups">
      {@render group('Display', displayItems)}
      <div class="side">
        {@render group('Game', gameItems)}
        {#if loaded.items.some((item) => !item.editable)}
          <p class="hint">
            Values the launcher cannot change safely are shown as text. Edit them in F1 or the file.
          </p>
        {/if}
        <div class="savebar">
          <button class="primary" disabled={locked || !dirty} onclick={save}>Save Changes</button>
        </div>
      </div>
    </div>
  {:else if !error}
    <p class="muted">Loading...</p>
  {/if}
</div>

<style>
  .card {
    padding: 12px 10px;
  }

  /* Two columns keep every setting and Save in view at the fixed window size. */
  .groups {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 14px;
  }

  .side {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }

  .setting {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 168px;
    align-items: center;
    gap: 8px;
    min-height: 38px;
    padding: 0 4px 0 10px;
    border: 1px solid transparent;
  }

  .setting:hover {
    background: var(--select-fill);
    border-color: var(--select-line);
  }

  .locked {
    display: flex;
    flex-wrap: wrap;
    gap: 4px 12px;
    align-items: baseline;
  }

  .savebar {
    margin-top: auto;
    display: flex;
    justify-content: flex-end;
  }

</style>
