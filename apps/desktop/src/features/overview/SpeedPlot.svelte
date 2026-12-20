<script lang="ts">
  import { t } from '../../i18n/index.svelte'
  import { untrack } from 'svelte'
  import { Tween } from 'svelte/motion'
  import { quartOut } from 'svelte/easing'
  import { indicator, reduceMotion } from '../../lib/motion'
  import { api } from '../../lib/api'
  import type { Snapshot } from '../../lib/types'
  import { bytes, time } from '../../lib/format'
  import { handle } from '../../lib/state.svelte'
  let { s }: { s: Snapshot } = $props()
  let period = $state(60),
    history = $state<{ period: number; samples: Snapshot['rates'] }>({ period: 0, samples: [] }),
    hover = $state(false)
  // Keep the previous trace visible until the new interval's data arrives.
  let data = $derived(period === 60 || !history.period ? s.rates : history.samples)
  let current = $derived(s.rates.at(-1))
  let scale = $state(1e6)
  const curve = new Tween(Array<number>(120).fill(0), { easing: quartOut })
  // Keep the outgoing points just outside the plot until the scroll ends.
  // Time advances horizontally. Only a new scale or an open bucket changes Y.
  const pan = new Tween(0)
  let outgoing = $state.raw<number[]>([])
  let lastTime: number | undefined
  let drawn = 0
  let previous: number[] = []
  const timestamp = $derived(current?.[0])
  const times = $derived([
    [60, t('speed.minute')],
    [300, t('speed.five')],
    [3600, t('speed.hour')],
  ] as const)
  const intervals = $derived(period === 300 ? 5 : 6)
  const ticks = $derived(
    Array.from(
      { length: intervals + 1 },
      (_, index) => ((intervals - index) * (period === 60 ? 60 : period / 60)) / intervals,
    ),
  )
  const getX = (i: number) => (i * 1000) / 59
  const point = (i: number) => data[data.length - 60 + i]
  // One interpolated position drives both the rule and the time readout.
  const cursor = new Tween(0, { easing: quartOut })
  const entry = $derived(point(Math.max(0, Math.round(cursor.current - (pan.current * 59) / 1000))))
  function track(event: PointerEvent & { currentTarget: HTMLDivElement }) {
    const { left, width } = event.currentTarget.getBoundingClientRect()
    if (!width) return
    const position = Math.min(59, Math.max(0, ((event.clientX - left) / width) * 59))
    void cursor.set(position, { duration: !hover || reduceMotion() ? 0 : 125 })
    hover = true
  }
  function points(col: 1 | 2) {
    const values = [...outgoing, ...curve.current]
    return Array.from(
      { length: values.length / 2 },
      (_, i) => getX(i - outgoing.length / 2) + ',' + (179 - 174 * values[2 * i + col - 1]).toFixed(3),
    ).join(' ')
  }
  const download = $derived(points(1))
  const served = $derived(points(2))
  $effect(() => {
    const p = period
    if (p !== 60 && history.period !== p) return
    const values = Array.from({ length: 120 }, (_, i) => point(i >> 1)?.[(i % 2) + 1] ?? 0)
    untrack(() => {
      const switched = drawn !== p
      const peak = Math.max(...values)
      const next = Math.max(1, Math.ceil((peak * 1.05) / 1e6)) * 1e6
      const oldScale = scale
      if (switched || peak > scale || next <= scale * 0.6) scale = next
      const end = data.at(-1)?.[0]
      const overlap = data.findIndex((sample) => sample[0] === lastTime)
      const advance = !switched && overlap >= 0 ? data.length - 1 - overlap : 0
      const gap = !switched && lastTime !== undefined && end !== lastTime && overlap === -1
      lastTime = end
      const dest = values.map((value) => value / scale)
      const less = reduceMotion()
      if (advance > 0 && advance < 60 && !less) {
        const trim = 2 * advance
        outgoing = previous.slice(0, trim)
        // Align each old ordinate with its own timestamp before the pan.
        // Include incoming samples beyond the right edge so no line fades in.
        const aligned = [...previous.slice(trim), ...dest.slice(-trim)]
        void curve.set(aligned, { duration: 0 })
        void pan.set(getX(advance), { duration: 0 })
        void pan.set(0, { duration: p === 60 ? 920 : 660 })
        if (oldScale !== scale || aligned.some((n, i) => n !== dest[i]))
          void curve.set(dest, { duration: 280 })
      } else {
        if (switched || gap || less) {
          outgoing = []
          void pan.set(0, { duration: 0 })
        }
        if (!switched && dest.every((value, i) => previous[i] === value)) return
        if (!drawn && !less)
          void curve.set(
            dest.map((n) => n * 0.22),
            { duration: 0 },
          )
        void curve.set(dest, { duration: less || gap ? 0 : switched ? 560 : 280 })
      }
      previous = dest
      drawn = p
    })
  })
  $effect(() => {
    const p = period
    void timestamp
    let active = true
    if (p !== 60)
      api
        .chart(p)
        .then((result) => {
          if (active) history = { period: p, samples: result }
        })
        .catch((err) => {
          if (active) handle(err)
        })
    return () => {
      active = false
    }
  })
</script>

<div class="spread top">
  <div class="row heading">
    <h2>{t('speed.title')}</h2>
    <strong>{((current?.[1] || 0) / 1e6).toFixed(1)} <small>MB/s</small></strong>
    <span><i class="legend-dot download"></i>{t('speed.download')}</span><span
      ><i class="legend-dot serve"></i>{t('speed.local')} {bytes(current?.[2] || 0)}/s</span
    >
  </div>
  <div class="segment sliding range" use:indicator>
    {#each times as [v, label]}<button
        aria-pressed={period === v}
        onclick={() => {
          hover = false
          period = v
        }}>{label}</button
      >{/each}
  </div>
</div>
<div class="chart">
  <div class="axis">
    {#each [4, 3, 2, 1, 0] as v}<span>{((scale / 1e6) * v) / 4}</span>{/each}
  </div>
  <div
    class="plot"
    role="img"
    aria-label={t('speed.chart')}
    onpointerenter={track}
    onpointermove={track}
    onpointerleave={() => (hover = false)}
    onpointercancel={() => (hover = false)}
  >
    <svg viewBox="0 0 1000 180" preserveAspectRatio="none" aria-hidden="true">
      <defs>
        <linearGradient id="under" x1="0" x2="0" y1="0" y2="1"
          ><stop offset="0" stop-color="var(--blue)" stop-opacity=".28" /><stop
            offset="1"
            stop-color="var(--blue)"
            stop-opacity=".02"
          /></linearGradient
        >
      </defs>
      {#each Array(13) as _, i}<path
          d={'M0 ' + i * 15 + 'H1000'}
          stroke={i % 3 === 0 ? 'var(--grid)' : 'var(--minor)'}
          stroke-width="1"
        />{/each}
      {#each Array(61) as _, i}<path
          d={'M' + (i * 1000) / 60 + ' 0V180'}
          stroke={i % (60 / intervals) === 0 ? 'var(--grid)' : 'var(--minor)'}
        />{/each}
      {#key period}<g class="series" transform={'translate(' + pan.current + ' 0)'}>
          <polygon
            points={getX(-outgoing.length / 2) + ',180 ' + download + ' 1000,180'}
            fill="url(#under)"
          />
          <polyline
            points={served}
            stroke="var(--net)"
            stroke-width="1.7"
            fill="none"
            stroke-linejoin="round"
          />
          <polyline
            points={download}
            stroke="var(--blue)"
            stroke-width="2.2"
            fill="none"
            stroke-linejoin="round"
          />
        </g>{/key}
    </svg>
    <div
      class="probe"
      class:visible={hover}
      aria-hidden="true"
      style:--cursor={(cursor.current / 59) * 100 + '%'}
    >
      <div class="guide"></div>
      <div class="tip">
        <b>{entry ? time(entry[0]).slice(6) : t('speed.noSample')}</b>
        <div>{t('speed.download')} {entry ? bytes(entry[1]) + '/s' : '—'}</div>
        <div>{t('speed.served')} {entry ? bytes(entry[2]) + '/s' : '—'}</div>
      </div>
    </div>
  </div>
  {#key period}
    <div class="xticks">
      {#each ticks as tick, i}
        <span style:left={(i * 100) / intervals + '%'}
          >{tick === 0
            ? t('speed.now')
            : t(period === 60 ? 'speed.secondsAgo' : 'speed.minutesAgo', { n: tick })}</span
        >
      {/each}
    </div>
  {/key}
</div>

<style>
  .top {
    padding: 16px 0;
    gap: 12px;
    flex-wrap: wrap;
  }
  .heading {
    gap: 20px;
    flex-wrap: wrap;
  }
  .heading h2 {
    font-size: 16px;
  }
  .heading strong {
    font-size: 23px;
    letter-spacing: -0.03em;
  }
  .heading span {
    font-size: 12px;
    color: var(--sub);
  }
  .download {
    background: var(--blue);
  }
  .serve {
    background: var(--net);
  }
  .chart {
    display: grid;
    grid-template-columns: 37px 1fr;
    grid-template-rows: clamp(145px, 22vh, 255px) 25px;
    color: var(--sub);
    font-size: 12px;
  }
  .axis {
    display: flex;
    flex-direction: column;
    justify-content: space-between;
    margin-block: -8px;
    text-align: right;
    padding-right: 10px;
    font-size: 11px;
  }
  .plot {
    position: relative;
    cursor: crosshair;
  }
  .plot svg {
    width: 100%;
    height: 100%;
    overflow: hidden;
  }
  .series {
    animation: trace-in 360ms var(--ease) backwards;
  }
  @keyframes trace-in {
    from {
      opacity: 0.48;
    }
  }
  @keyframes labels-in {
    from {
      opacity: 0.4;
      translate: 0 3px;
    }
  }
  .xticks {
    animation: labels-in 300ms var(--ease) backwards;
    grid-column: 2;
    position: relative;
    padding-top: 8px;
  }
  .xticks span {
    position: absolute;
    transform: translateX(-50%);
    white-space: nowrap;
  }
  .xticks span:first-child {
    transform: none;
  }
  .xticks span:last-child {
    transform: translateX(-100%);
  }
  .probe {
    position: absolute;
    inset: 0;
    pointer-events: none;
    opacity: 0;
    transition: opacity 120ms ease-out;
  }
  .probe.visible {
    opacity: 1;
    transition-duration: 165ms;
  }
  .guide {
    position: absolute;
    inset-block: 0;
    left: var(--cursor);
    border-left: 1px dashed var(--part);
    transform: scaleY(0.88);
    transition: transform 155ms var(--ease);
  }
  .visible .guide {
    transform: scaleY(1);
  }
  .visible .tip {
    transform: translateY(0) scale(1);
  }
  .tip {
    left: clamp(0px, var(--cursor) - 80px, 100% - 160px);
    transform: translateY(5px) scale(0.97);
    transition: transform 165ms var(--ease);
    font-variant-numeric: tabular-nums;
    white-space: nowrap;
    position: absolute;
    top: 10%;
    color: var(--on-tip);
    background: var(--tip);
    border-radius: 8px;
    padding: 10px 13px;
    width: 160px;
    box-shadow: var(--layer-shadow);
    line-height: 1.75;
    pointer-events: none;
  }
</style>
