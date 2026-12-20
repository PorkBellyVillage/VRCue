<script lang="ts">
  let {
    value,
    label,
    change,
    disabled = false,
  }: { value: boolean; label: string; change: (v: boolean) => void; disabled?: boolean } = $props()
</script>

<button
  role="switch"
  type="button"
  aria-label={label}
  aria-checked={value}
  {disabled}
  onclick={() => change(!value)}
></button>

<style>
  button {
    height: 22px;
    width: 40px;
    flex-shrink: 0;
    position: relative;
    background: var(--part);
    border-radius: 20px;
    transition: background 0.22s;
  }
  button:before {
    content: '';
    position: absolute;
    left: 3px;
    top: 3px;
    width: 16px;
    height: 16px;
    border-radius: 20px;
    box-shadow: var(--small-shadow);
    background: var(--on-action);
    transition: transform 0.28s var(--ease);
  }
  button[aria-checked='true'] {
    background: var(--action);
  }
  button[aria-checked='true']:before {
    transform: translateX(18px);
  }
</style>
