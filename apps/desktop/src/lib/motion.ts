import type { TransitionConfig } from 'svelte/transition'

const reduced = matchMedia('(prefers-reduced-motion: reduce)')
export function reduceMotion() {
  return document.documentElement.dataset.motion === 'reduce' || reduced.matches
}

// A single track follows the selected button. Observe text reflow as well as
// selection changes so a locale switch or a DPI change can't leave stale bounds.
export function indicator(track: HTMLElement) {
  function measure() {
    const button = track.querySelector<HTMLElement>(':scope > button[aria-pressed="true"]')
    if (!button) return
    track.style.setProperty('--indicator-x', button.offsetLeft + 'px')
    track.style.setProperty('--indicator-width', button.offsetWidth + 'px')
  }
  const resize = new ResizeObserver(measure)
  function observe() {
    resize.disconnect()
    resize.observe(track)
    for (const button of track.children) resize.observe(button)
    measure()
  }
  const changes = new MutationObserver((records) => {
    if (records.some((r) => r.type === 'childList' && r.target === track)) observe()
    else measure()
  })
  changes.observe(track, { subtree: true, childList: true, attributeFilter: ['aria-pressed'] })
  observe()
  return {
    destroy() {
      resize.disconnect()
      changes.disconnect()
    },
  }
}

// Svelte keeps the dialog in the top layer until its actual outro finishes.
// A reversed transition resumes from the current frame, including on rapid Esc.
export function dialogMotion(
  _: HTMLDialogElement,
  __: undefined,
  { direction }: { direction: 'in' | 'out' | 'both' },
): TransitionConfig {
  const less = reduceMotion()
  const leaving = direction === 'out'
  return {
    duration: less ? 140 : leaving ? 160 : 245,
    easing: leaving ? (x) => x * x : (x) => 1 - (1 - x) ** 4,
    css: (t, u) =>
      'opacity:' +
      t +
      ';' +
      (less ? '' : 'transform: translateY(' + 12 * u + 'px) scale(' + (1 - 0.016 * u) + ');'),
  }
}
