// Share visibility tracking across the table. Limit concurrent IPC and image
// decoding on entry, and skip queued work as soon as a row leaves the viewport.
type Load = (current: () => boolean) => Promise<void>
type Cover = { load: Load; release: () => void; generation: number }
const rows = new Map<Element, Cover>()
const queue = new Set<Cover>()
const maxLoads = 3
let loading = 0
const observer = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      const row = rows.get(entry.target)
      if (!row) continue
      if (entry.isIntersecting && !document.hidden) queue.add(row)
      else release(row)
    }
    drain()
  },
  { rootMargin: '160px' },
)

function drain() {
  while (loading < maxLoads && queue.size && !document.hidden) {
    const row = queue.values().next().value!
    queue.delete(row)
    const ticket = ++row.generation
    loading++
    void row
      .load(() => ticket === row.generation && !document.hidden)
      .catch(() => {
        /* Keep the fallback icon when a preview is unavailable. */
      })
      .finally(() => {
        loading--
        drain()
      })
  }
}
function release(row: Cover) {
  queue.delete(row)
  row.generation++
  row.release()
}
function visibility() {
  if (document.hidden) {
    observer.disconnect()
    rows.forEach(release)
  } else {
    rows.forEach((_, el) => observer.observe(el))
  }
}

export function observeCover(el: Element, load: Load, cleanup: () => void) {
  const row = { load, release: cleanup, generation: 0 }
  rows.set(el, row)
  if (rows.size === 1) document.addEventListener('visibilitychange', visibility)
  if (!document.hidden) observer.observe(el)
  return () => {
    observer.unobserve(el)
    release(row)
    rows.delete(el)
    if (!rows.size) document.removeEventListener('visibilitychange', visibility)
  }
}
