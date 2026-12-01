<script lang="ts" generics="T">
  let {
    choices,
    value,
    onchange,
    label,
    disabled = false,
  }: {
    choices: { value: T; label: string }[];
    value: T;
    onchange: (value: T) => void;
    label: string;
    disabled?: boolean;
  } = $props();

  const index = $derived(choices.findIndex((c) => c.value === value));
  // A value outside the list can step either way, as in the game's Options page.
  const canLeft = $derived(!disabled && index !== 0 && choices.length > 0);
  const canRight = $derived(!disabled && index !== choices.length - 1 && choices.length > 0);

  function step(direction: number) {
    const next = index < 0 ? (direction > 0 ? 0 : choices.length - 1) : index + direction;
    if (!disabled && next >= 0 && next < choices.length) onchange(choices[next].value);
  }

  function onkeydown(e: KeyboardEvent) {
    if (e.key === 'ArrowLeft' || e.key === 'ArrowRight') {
      e.preventDefault();
      step(e.key === 'ArrowLeft' ? -1 : 1);
    }
  }
</script>

<div
  class="stepper"
  class:disabled
  role="spinbutton"
  tabindex={disabled ? -1 : 0}
  aria-label={label}
  aria-valuenow={index}
  aria-valuemin={0}
  aria-valuemax={choices.length - 1}
  aria-valuetext={index >= 0 ? choices[index].label : String(value)}
  aria-disabled={disabled}
  {onkeydown}
>
  <button class="arrow" tabindex="-1" aria-label="Previous" disabled={!canLeft} onclick={() => step(-1)}>
    <svg viewBox="0 0 10 10"><path d="M7 1 2 5l5 4z" /></svg>
  </button>
  <span class="value">{index >= 0 ? choices[index].label : String(value)}</span>
  <button class="arrow" tabindex="-1" aria-label="Next" disabled={!canRight} onclick={() => step(1)}>
    <svg viewBox="0 0 10 10"><path d="M3 1l5 4-5 4z" /></svg>
  </button>
</div>

<style>
  .stepper {
    display: grid;
    grid-template-columns: 28px minmax(0, 1fr) 28px;
    align-items: center;
    height: 32px;
    min-width: 0;
  }

  .stepper:focus-visible {
    outline-offset: 0;
  }

  .value {
    text-align: center;
    color: var(--value);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  :global(.setting:hover) .value,
  :global(.picker:hover) .value,
  .stepper:focus-visible .value {
    color: var(--text);
  }

  .arrow,
  .arrow:hover:not(:disabled) {
    padding: 0;
    height: 100%;
    display: grid;
    place-items: center;
    background: transparent;
    border: none;
  }

  .arrow svg {
    width: 12px;
    height: 12px;
    fill: var(--arrow);
    transition: transform 0.1s;
  }

  .arrow:hover:not(:disabled) svg {
    transform: scale(1.2);
  }

  .arrow:disabled {
    opacity: 0.25;
    cursor: default;
  }

  .disabled .value {
    opacity: 0.45;
  }
</style>
