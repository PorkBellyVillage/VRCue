<script lang="ts">
  import { t } from '../i18n/index.svelte'
  import { dialogMotion } from '../lib/motion'
  import { onMount, type Snippet } from 'svelte'
  import { X } from '@lucide/svelte'
  let {
    title,
    close,
    children,
    width = 475,
    locked = false,
  }: { title: string; close: () => void; children: Snippet; width?: number; locked?: boolean } = $props()
  let dialog: HTMLDialogElement
  onMount(() => {
    const trigger = document.activeElement
    const node = dialog
    node.showModal()
    return () => {
      node.close()
      if (trigger instanceof HTMLElement && trigger.isConnected) trigger.focus({ preventScroll: true })
    }
  })
</script>

<dialog
  bind:this={dialog}
  in:dialogMotion|global
  out:dialogMotion|global
  onoutrostart={() => dialog.classList.add('closing')}
  onintrostart={() => dialog.classList.remove('closing')}
  oncancel={(e) => {
    e.preventDefault()
    if (!locked) close()
  }}
  aria-label={title}
  style:max-width={width + 'px'}
>
  <div class="spread">
    <h2>{title}</h2>
    <button type="button" class="icon" aria-label={t('common.close')} disabled={locked} onclick={close}
      ><X /></button
    >
  </div>
  {@render children()}
</dialog>

<style>
  dialog {
    width: 94vw;
    max-height: 93vh;
    background: var(--dialog);
    color: var(--ink);
    padding: 21px 24px 24px;
    border: 1px solid var(--line);
    border-radius: 16px;
    box-shadow: var(--layer-shadow);
    overflow: auto;
    scrollbar-width: thin;
  }
  dialog::backdrop {
    background: var(--backdrop);
    backdrop-filter: blur(3px);
    transition: opacity 155ms ease-out;
  }
  dialog:global(.closing)::backdrop {
    opacity: 0;
  }
  @starting-style {
    dialog[open]::backdrop {
      opacity: 0;
    }
  }
  .spread {
    margin-bottom: 20px;
  }
  h2 {
    font-size: 18px;
  }
</style>
