/** Fits the mixer to the window: picks an arrangement and zooms the page.
 *  Page zoom (not CSS transforms) keeps pointer positions and layout sizes in
 *  the same units, so faders and pads need no correction.
 */
import { IS_TAURI } from "../ipc";
import { windowSize, onWindowResize, setPageZoom } from "../window";
import { fitMixer, type Channels, type Fit } from "../utils/fit";

class LayoutStore {
  fit = $state<Fit>({ zoom: 1, rows: 1, colorPad: true });
  #channels: Channels = { hardware: 0, virtual: 0, buses: 0 };
  #watching = false;
  #zoom = 1;

  /** Call whenever the number of channels changes. */
  setChannels(channels: Channels): void {
    this.#channels = channels;
    if (!this.#watching) {
      this.#watching = true;
      void onWindowResize(() => void this.#update());
    }
    void this.#update();
  }

  async #update(): Promise<void> {
    const next = fitMixer(await windowSize(), this.#channels);
    this.fit = next;
    if (next.zoom === this.#zoom) return;
    this.#zoom = next.zoom;
    await setPageZoom(next.zoom);
    // Canvases size their backing store from the pixel ratio, which zoom changes.
    if (IS_TAURI) window.dispatchEvent(new Event("lm-zoom"));
  }
}

export const layout = new LayoutStore();
