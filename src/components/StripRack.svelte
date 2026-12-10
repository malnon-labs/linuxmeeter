<script lang="ts">
  import { mixer } from "../lib/state/mixer.svelte";
  import { layout } from "../lib/state/layout.svelte";
  import InputStrip from "./InputStrip.svelte";
  import BusStrip from "./BusStrip.svelte";

  let hardware = $derived(mixer.strips.filter((s) => s.kind === "hardware"));
  let virtual = $derived(mixer.strips.filter((s) => s.kind === "virtual"));

  $effect(() => {
    layout.setChannels({ hardware: hardware.length, virtual: virtual.length, buses: mixer.buses.length });
  });
</script>

<main class="rack" class:two={layout.fit.rows === 2} class:nopad={!layout.fit.colorPad}>
  {#if hardware.length}
    <section class="group" style:--columns={hardware.length}>
      <div class="grouplabel">Hardware</div>
      <div class="striprow">
        {#each hardware as strip (strip.id)}
          <InputStrip {strip} />
        {/each}
      </div>
    </section>
  {/if}

  {#if virtual.length}
    <section class="group" style:--columns={virtual.length}>
      <div class="grouplabel">Virtual</div>
      <div class="striprow">
        {#each virtual as strip (strip.id)}
          <InputStrip {strip} />
        {/each}
      </div>
    </section>
  {/if}

  <section class="group busgroup" style:--columns={Math.max(1, mixer.buses.length)}>
    <div class="grouplabel">Buses</div>
    <div class="striprow">
      {#each mixer.buses as bus (bus.id)}
        <BusStrip {bus} />
      {/each}
    </div>
  </section>
</main>

<style>
  /* Sizes here are mirrored in lib/utils/fit.ts, which zooms the page so that
     they fit the window. */
  .rack {
    --fader-h: 130px;
    --channel-min: 122px;
    --channel-max: 150px;
    flex: 1;
    display: flex;
    /* `safe`: when the strips overflow, keep the left ones reachable. */
    justify-content: safe center;
    align-items: stretch;
    min-width: 0;
    min-height: 0;
    gap: 12px;
    padding: 12px;
    background: var(--bg-1);
    overflow: auto;
  }
  .rack.two {
    --fader-h: 90px;
    flex-wrap: wrap;
    align-content: stretch;
    row-gap: 8px;
  }
  .rack.nopad :global(.colorpad) {
    display: none;
  }
  .group {
    --natural: calc(var(--columns) * var(--channel-min) + (var(--columns) - 1) * 8px);
    display: flex;
    flex-direction: column;
    gap: 6px;
    flex: var(--columns) 1 var(--natural);
    /* Strips grow a little in a wide window, never into billboards. */
    max-width: calc(var(--columns) * var(--channel-max) + (var(--columns) - 1) * 8px);
    min-width: var(--natural);
  }
  .busgroup {
    --channel-min: 84px;
    --channel-max: 120px;
  }
  /* Inputs always share the first row: let them shrink rather than wrap when a
     scrollbar or rounding takes a few pixels. */
  .rack.two .group {
    flex-basis: 0;
    min-width: 0;
  }
  /* Its own row, under the inputs. The group must be as wide as the rack, or
     it slides up beside them; the strips themselves stay capped. */
  .rack.two .busgroup {
    flex-basis: 100%;
    max-width: none;
  }
  .rack.two .busgroup .striprow {
    grid-template-columns: repeat(var(--columns), minmax(0, var(--channel-max)));
    justify-content: center;
  }
  /* Tighter strips, so GATE and COMP keep some air between them. */
  .rack.two :global(.strip) {
    padding-left: 5px;
    padding-right: 5px;
    gap: 7px;
  }
  .rack.two :global(.knob .lbl) {
    font-size: 9px;
    letter-spacing: 0;
    padding: 0;
  }
  .grouplabel {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.08em;
    text-transform: uppercase;
    color: var(--text-2);
    padding-left: 2px;
  }
  .striprow {
    display: grid;
    grid-template-columns: repeat(var(--columns), minmax(0, 1fr));
    align-items: stretch;
    gap: 8px;
    flex: 1;
  }
</style>
