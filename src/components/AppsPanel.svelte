<script lang="ts">
  import { mixer } from "../lib/state/mixer.svelte";
  import { ui } from "../lib/state/ui.svelte";

  let strips = $derived(mixer.strips.filter((s) => s.kind === "virtual"));

  function choose(name: string, value: string) {
    mixer.setAppStrip(name, value === "" ? null : Number(value));
  }
  function close() {
    ui.appsOpen = false;
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") close();
  }
</script>

<svelte:window {onkeydown} />

<!-- scrim click closes; Esc handled on window -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions -->
<div class="scrim" onclick={(e) => e.target === e.currentTarget && close()}>
  <div class="panel" role="dialog" aria-label="Apps">
    <header>
      <span class="title">APPS</span>
      <button class="closebtn" title="Close" aria-label="Close" onclick={close}>
        <svg width="10" height="10" viewBox="0 0 10 10"><path d="M1.5 1.5l7 7M8.5 1.5l-7 7" stroke="currentColor" stroke-width="1.25" /></svg>
      </button>
    </header>
    <p class="hint">Apps show up here while they make sound. Pick a channel to keep one there; apps you don't set aren't saved.</p>

    {#if mixer.apps.length === 0}
      <p class="empty">Nothing is playing yet. Start some audio and it will appear here.</p>
    {:else}
      <ul>
        {#each mixer.apps as app (app.name)}
          <li>
            <span class="dot" class:playing={app.playing} title={app.playing ? "Playing now" : "Not playing"}></span>
            <span class="name" title={app.name}>{app.name}</span>
            <select
              aria-label="Channel for {app.name}"
              class:set={app.strip !== null}
              value={app.strip === null ? "" : String(app.strip)}
              onchange={(e) => choose(app.name, e.currentTarget.value)}
            >
              <option value="">not set</option>
              {#each strips as s (s.id)}
                <option value={String(s.id)}>{s.label}</option>
              {/each}
            </select>
            <button
              class="forget"
              title="Forget this app"
              aria-label="Forget {app.name}"
              disabled={app.strip === null}
              onclick={() => mixer.setAppStrip(app.name, null)}
            >
              ×
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .scrim {
    position: fixed;
    inset: 0;
    z-index: 40;
    background: rgba(10, 11, 13, 0.7);
    display: flex;
    align-items: center;
    justify-content: center;
  }
  .panel {
    width: min(420px, calc(100vw - 24px));
    max-height: calc(100vh - 24px);
    background: var(--bg-2);
    border: 1px solid var(--border-1);
    border-radius: 6px;
    box-shadow: inset 0 1px 0 var(--hl-top), 0 8px 24px rgba(0, 0, 0, 0.6);
    padding: 12px;
    display: flex;
    flex-direction: column;
    gap: 10px;
  }
  header {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .title {
    flex: 1;
    font-size: 12px;
    font-weight: 600;
    letter-spacing: 0.08em;
  }
  .closebtn {
    width: 24px;
    height: 22px;
    display: flex;
    align-items: center;
    justify-content: center;
    color: var(--text-2);
    border-radius: 2px;
  }
  .closebtn:hover {
    background: var(--mute);
    color: #fff;
  }
  .hint,
  .empty {
    margin: 0;
    font-size: 11px;
    line-height: 1.5;
    color: var(--text-2);
  }
  .empty {
    padding: 12px 0;
    text-align: center;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
    overflow: auto;
    min-height: 0;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  li {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 4px 4px 4px 8px;
    background: var(--bg-3);
    border-radius: 2px;
  }
  .dot {
    flex: none;
    width: 6px;
    height: 6px;
    border-radius: 50%;
    border: 1px solid var(--text-3);
  }
  .dot.playing {
    background: var(--accent);
    border-color: var(--accent);
  }
  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: 12px;
    color: var(--text-1);
  }
  select {
    /* The native widget sits its text low and clips it when the page is zoomed
       out, so draw our own with an arrow. */
    appearance: none;
    flex: none;
    width: 130px;
    height: 24px;
    padding: 0 22px 0 8px;
    line-height: 22px;
    background: var(--bg-1)
      url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='10' height='10'%3E%3Cpath d='M2.5 4l2.5 2.5L7.5 4' fill='none' stroke='%23999' stroke-width='1.25'/%3E%3C/svg%3E")
      no-repeat right 6px center;
    color: var(--text-2);
    border: 1px solid var(--border-0);
    border-radius: 2px;
    font-size: 12px;
  }
  option {
    background: var(--bg-2);
    color: var(--text-1);
  }
  select.set {
    color: var(--accent);
    border-color: var(--accent);
  }
  .forget {
    width: 22px;
    height: 22px;
    border-radius: 2px;
    color: var(--text-2);
    font-size: 14px;
  }
  .forget:hover:not(:disabled) {
    background: var(--mute);
    color: #fff;
  }
  .forget:disabled {
    visibility: hidden;
  }
</style>
