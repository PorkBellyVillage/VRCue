// Mount a viewport and a small overscan first. Spread the rest of the first
// page across frames without shifting the pager or replaying the animation on
// every snapshot. Svelte cancels outstanding frames on navigation.
export function initialRows<T>(read: () => T[], rowHeight: number) {
  let limit = $state(Math.ceil(window.innerHeight / rowHeight) + 2)
  const visible = $derived(read().slice(0, limit))
  const remaining = $derived(Math.max(0, read().length - limit))
  $effect(() => {
    if (!remaining) return
    const frame = requestAnimationFrame(() => {
      limit += 8
    })
    return () => cancelAnimationFrame(frame)
  })
  return {
    get visible() {
      return visible
    },
    get space() {
      return remaining * rowHeight
    },
  }
}
