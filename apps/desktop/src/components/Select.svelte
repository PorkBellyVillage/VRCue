<script lang="ts">
  import { t } from '../i18n/index.svelte'
  import { tick } from 'svelte'
  import { ChevronDown, Check } from '@lucide/svelte'
  import type { Choice } from '../lib/types'

  let {
    value,
    options,
    label,
    change,
    placeholder,
    disabled = false,
    wide = false,
    small = false,
  }: {
    value: string
    options: Choice[]
    label: string
    change: (v: string) => void
    placeholder?: string
    disabled?: boolean
    wide?: boolean
    small?: boolean
  } = $props()
  let open = $state(false)
  let trigger: HTMLButtonElement
  let panel = $state<HTMLDivElement>()
  let outer: HTMLDivElement
  let current = $derived(options.find((o) => o.value === value))
  let index = $state(0)

  function close(focus = false) {
    open = false
    if (focus) trigger.focus()
  }
  async function show() {
    if (open) {
      close()
      return
    }
    const r = trigger.getBoundingClientRect()
    index = Math.max(
      0,
      options.findIndex((o) => o.value === value),
    )
    open = true
    await tick()
    if (!panel) return
    panel.showPopover()
    const width = Math.min(Math.max(145, r.width, panel.scrollWidth + 12), innerWidth - 24)
    const below = innerHeight - r.bottom - 12,
      above = r.top - 12
    const up = below < Math.min(panel.scrollHeight, 235) && above > below
    panel.style.width = width + 'px'
    panel.style.maxHeight = Math.min(300, Math.max(80, up ? above : below)) + 'px'
    panel.style.left = Math.max(12, Math.min(innerWidth - width - 12, r.left)) + 'px'
    if (up) panel.style.bottom = innerHeight - r.top + 5 + 'px'
    else panel.style.top = r.bottom + 5 + 'px'
    panel.querySelectorAll('button')[index]?.focus({ preventScroll: true })
    panel.querySelectorAll('button')[index]?.scrollIntoView({ block: 'nearest' })
  }
  function select(v: string) {
    close(true)
    change(v)
  }
  function key(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault()
      e.stopPropagation()
      close(true)
    }
    if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
      e.preventDefault()
      index = (index + (e.key === 'ArrowDown' ? 1 : -1) + options.length) % options.length
      panel?.querySelectorAll('button')[index]?.focus()
    }
    if (e.key === 'Tab') close()
  }
  $effect(() => {
    if (!open) return
    function outside(e: Event) {
      if (!(e.target instanceof Node) || !outer?.contains(e.target)) close()
    }
    function moved(e: Event) {
      if (panel && !panel.contains(e.target as Node)) close()
    }
    document.addEventListener('pointerdown', outside, true)
    document.addEventListener('scroll', moved, true)
    window.addEventListener('resize', outside)
    return () => {
      document.removeEventListener('pointerdown', outside, true)
      document.removeEventListener('scroll', moved, true)
      window.removeEventListener('resize', outside)
    }
  })
</script>

<div class="select" class:wide class:small bind:this={outer}>
  <button
    type="button"
    class="trigger"
    class:open
    bind:this={trigger}
    aria-haspopup="listbox"
    aria-label={label}
    aria-expanded={open}
    {disabled}
    onclick={show}
    onkeydown={(e) => {
      if (e.key === 'ArrowDown') {
        e.preventDefault()
        show()
      }
    }}
  >
    <span class="ell">{current?.label ?? placeholder ?? t('common.select')}</span><ChevronDown />
  </button>
  {#if open}
    <div
      bind:this={panel}
      class="choices"
      popover="manual"
      role="listbox"
      aria-label={label}
      tabindex="-1"
      onkeydown={key}
    >
      {#each options as o}
        <button
          type="button"
          role="option"
          aria-selected={o.value === value}
          onclick={() => select(o.value)}
          ><span class="ell">{o.label}</span>{#if o.value === value}<Check />{/if}</button
        >
      {/each}
    </div>
  {/if}
</div>

<style>
  .select {
    display: inline-flex;
    min-width: 115px;
    max-width: 230px;
  }
  .select.wide {
    display: flex;
    min-width: 0;
    max-width: none;
    width: 100%;
  }
  .trigger {
    display: flex;
    justify-content: space-between;
    background: var(--soft);
    height: 39px;
    padding: 0 12px;
    gap: 16px;
    border: 1px solid var(--line);
    border-radius: 8px;
    width: 100%;
    font-weight: 450;
  }
  .trigger :global(svg) {
    width: 15px;
    transition: transform 0.19s;
  }
  .trigger.open {
    border-color: var(--blue);
  }
  .trigger.open :global(svg) {
    transform: rotate(180deg);
  }
  .small .trigger {
    height: 32px;
    font-size: 13px;
    gap: 10px;
  }
  .choices {
    position: fixed;
    margin: 0;
    inset: auto;
    color: var(--ink);
    z-index: 2000;
    min-width: 138px;
    max-width: min(360px, 92vw);
    width: max-content;
    border-radius: 10px;
    background: var(--raised);
    border: 1px solid var(--line);
    box-shadow: var(--layer-shadow);
    padding: 5px;
    overflow: auto;
    scrollbar-width: thin;
    animation: appear 0.18s var(--ease);
  }
  .choices button {
    font-size: 13px;
    font-weight: 450;
    width: 100%;
    justify-content: space-between;
    gap: 20px;
    padding: 8px 10px;
    display: flex;
  }
  .choices button:focus-visible,
  .choices button:hover {
    background: var(--soft);
    outline: none;
  }
  .choices button[aria-selected='true'] {
    color: var(--blue);
    background: var(--pale);
    font-weight: 600;
  }
</style>
