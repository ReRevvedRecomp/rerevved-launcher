<script lang="ts">
  import Icon from './Icon.svelte';
  import { dismiss, toasts } from './toast.svelte';
</script>

<div class="toasts" aria-live="polite">
  {#each toasts as t (t.id)}
    <div class="toast kind-{t.kind}" role={t.kind === 'error' ? 'alert' : 'status'}>
      <Icon name={t.kind === 'error' ? 'alert' : 'check'} size={16} />
      <span class="selectable">{t.text}</span>
      <button class="x" aria-label="Dismiss" onclick={() => dismiss(t.id)}>
        <Icon name="x" size={14} />
      </button>
    </div>
  {/each}
</div>

<style>
  .toasts {
    position: fixed;
    left: 50%;
    bottom: 18px;
    transform: translateX(-50%);
    width: min(560px, calc(100% - 32px));
    display: flex;
    flex-direction: column;
    gap: 8px;
    z-index: 20;
    pointer-events: none;
  }

  .toast {
    pointer-events: auto;
    display: grid;
    grid-template-columns: 16px minmax(0, 1fr) auto;
    gap: 10px;
    align-items: start;
    padding: 10px 10px 10px 14px;
    background: var(--sunken);
    border: 1px solid var(--line-strong);
    border-left: 4px solid var(--ok);
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.5);
    font-size: 13px;
    animation: rise 0.16s ease-out;
  }

  .toast.kind-error {
    border-left-color: var(--danger-line);
  }

  .toast.kind-info {
    border-left-color: var(--gold);
  }

  .toast :global(svg) {
    margin-top: 2px;
  }

  .toast.kind-ok > :global(svg) {
    color: var(--ok);
  }

  .toast.kind-error > :global(svg) {
    color: var(--danger);
  }

  .x {
    padding: 2px;
    background: transparent;
    border: none;
    color: var(--muted);
    display: grid;
  }

  .x:hover:not(:disabled) {
    background: var(--hover);
    border: none;
  }

  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(6px);
    }
  }
</style>
