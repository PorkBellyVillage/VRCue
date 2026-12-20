<script lang="ts">
  import { t } from '../i18n/index.svelte'
  import { reduceMotion } from '../lib/motion'
  import { Minus, Plus } from '@lucide/svelte'
  let {
    value = $bindable(),
    min,
    max,
    label,
  }: { value: number; min: number; max: number; label: string } = $props()
  let field: HTMLInputElement
  let roll: Animation | undefined
  let press: Animation | undefined
  function step(delta: number, button: HTMLButtonElement) {
    const next = Math.min(max, Math.max(min, (value ?? min) + delta))
    if (next === value) return
    value = next
    roll?.cancel()
    press?.cancel()
    const less = reduceMotion()
    const fade = [{ opacity: 0.45 }, { opacity: 1 }]
    roll = field.animate(
      less
        ? fade
        : [
            { opacity: 0.25, transform: 'translateY(' + 8 * delta + 'px)' },
            { opacity: 1, transform: 'none' },
          ],
      { duration: less ? 140 : 230, easing: 'cubic-bezier(.19,.84,.21,1)' },
    )
    press = button
      .querySelector('svg')
      ?.animate(
        less
          ? fade
          : [
              { transform: 'scale(.68)' },
              { transform: 'scale(1.18)', offset: 0.46 },
              { transform: 'none' },
            ],
        { duration: less ? 140 : 235, easing: 'ease-out' },
      )
  }
</script>

<div>
  <button
    type="button"
    aria-label={t('common.decrease', { label })}
    disabled={value <= min}
    onclick={(e) => step(-1, e.currentTarget)}><Minus /></button
  >
  <input bind:this={field} aria-label={label} type="number" step="1" {min} {max} required bind:value />
  <button
    type="button"
    aria-label={t('common.increase', { label })}
    disabled={value >= max}
    onclick={(e) => step(1, e.currentTarget)}><Plus /></button
  >
</div>

<style>
  div {
    display: flex;
    flex: none;
    overflow: clip;
    align-items: center;
    border: 1px solid var(--line);
    border-radius: 8px;
    background: var(--soft);
  }
  input[type='number'] {
    border: none;
    appearance: textfield;
    width: 46px;
    padding: 7px 0;
    text-align: center;
    font-weight: 600;
    background: none;
  }
  input::-webkit-inner-spin-button,
  input::-webkit-outer-spin-button {
    appearance: none;
  }
  button {
    width: 34px;
    height: 34px;
    color: var(--sub);
  }
  button:hover:not(:disabled) {
    background: var(--pale);
  }
  button :global(svg.lucide) {
    width: 14px;
  }
</style>
