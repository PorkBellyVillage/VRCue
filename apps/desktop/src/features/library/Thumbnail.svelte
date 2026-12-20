<script lang="ts">
  import { FileVideo } from '@lucide/svelte'
  import type { Media } from '../../lib/types'
  import { thumbnail } from './covers'
  import { observeCover } from './cover-viewport'
  let { item }: { item: Media } = $props()
  let src = $state(''),
    container: HTMLSpanElement
  let id = $derived(item.status === 'complete' && !item.private ? item.id : '')
  $effect(() => {
    const key = id
    if (!key) return
    let url = ''
    return observeCover(
      container,
      async (current) => {
        const blob = await thumbnail(key, current)
        if (!current() || !blob) return
        url = URL.createObjectURL(blob)
        src = url
      },
      () => {
        if (url) URL.revokeObjectURL(url)
        src = url = ''
      },
    )
  })
</script>

<span class="thumb" bind:this={container}
  >{#if src}<img alt="" decoding="async" {src} />{:else}<FileVideo />{/if}</span
>

<style>
  .thumb {
    display: grid;
    place-items: center;
    overflow: hidden;
    border-radius: 5px;
    width: 62px;
    aspect-ratio: 16/9;
    background: var(--track);
    color: var(--muted);
    flex-shrink: 0;
  }
  .thumb img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    transform: var(--thumb-scale, none);
    transition: transform 210ms var(--ease);
    animation: cover-in 145ms ease-out;
  }
  @keyframes cover-in {
    from {
      opacity: 0;
    }
  }
</style>
