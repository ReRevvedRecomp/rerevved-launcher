<script lang="ts">
  import type { Snippet } from 'svelte';
  import Icon from './Icon.svelte';

  let {
    title,
    onclose,
    children,
    width = 420,
  }: { title: string; onclose: () => void; children: Snippet; width?: number } = $props();
</script>

<svelte:window onkeydown={(e) => e.key === 'Escape' && onclose()} />

<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="backdrop" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog" role="dialog" aria-modal="true" aria-label={title} style:width="{width}px">
    <header>
      <h2>{title}</h2>
      <button class="x" aria-label="Close" onclick={onclose}><Icon name="x" size={16} /></button>
    </header>
    <div class="body">
      {@render children()}
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    z-index: 10;
    display: grid;
    place-items: center;
    background: rgba(4, 10, 26, 0.66);
  }

  .dialog {
    max-width: calc(100% - 32px);
    background: var(--panel);
    border: 1px solid var(--panel-border);
    box-shadow: 0 18px 50px rgba(0, 0, 0, 0.55);
    animation: pop 0.14s ease-out;
  }

  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 10px 10px 10px 18px;
    background: linear-gradient(180deg, var(--tab-top), var(--tab-foot));
    border-bottom: 1px solid var(--tab-line);
  }

  h2 {
    font-size: 15px;
    font-weight: 600;
  }

  .x {
    padding: 4px;
    background: transparent;
    border: none;
    display: grid;
    color: var(--tab-text);
  }

  .x:hover:not(:disabled) {
    background: rgba(255, 255, 255, 0.1);
    border: none;
  }

  .body {
    padding: 18px;
  }

  @keyframes pop {
    from {
      opacity: 0;
      transform: scale(0.98);
    }
  }
</style>
