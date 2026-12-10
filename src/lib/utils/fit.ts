/** How to fit the mixer into a window. Shrink first, rearrange last:
 *  one row at full size, then one row zoomed out (dropping the color pad when
 *  height is what runs short), then inputs above buses.
 */
export interface Fit {
  /** Page zoom, 1 = full size. */
  zoom: number;
  /** 1: all channels side by side. 2: inputs above buses. */
  rows: 1 | 2;
  colorPad: boolean;
}

export interface Channels {
  hardware: number;
  virtual: number;
  buses: number;
}

/** Below this the 9px labels stop being readable; the mixer scrolls instead. */
export const MIN_ZOOM = 0.6;
/** One row is kept as long as it needs no more shrinking than this. */
const ONE_ROW_ZOOM = 0.7;

// Narrowest full-size dimensions, in CSS px. They mirror the component styles.
const STRIP_W = 122;
const BUS_W = 84;
const STRIP_GAP = 8;
const GROUP_GAP = 12;
const PADDING = 24;
const TOPBAR_H = 40;
// Heights are without the color pad.
const ONE_ROW_H = 510;
const TWO_ROWS_H = 740;
const COLOR_PAD_H = 80;

const groupWidth = (count: number, width: number) => count * width + Math.max(0, count - 1) * STRIP_GAP;

const rowWidth = (groups: number[]) => {
  const used = groups.filter((w) => w > 0);
  return used.reduce((sum, w) => sum + w, 0) + Math.max(0, used.length - 1) * GROUP_GAP + PADDING;
};

export function fitMixer(window: { width: number; height: number }, channels: Channels): Fit {
  const inputs = [groupWidth(channels.hardware, STRIP_W), groupWidth(channels.virtual, STRIP_W)];
  const buses = groupWidth(channels.buses, BUS_W);
  const oneWide = rowWidth([...inputs, buses]);
  const twoWide = Math.max(rowWidth(inputs), rowWidth([buses]));

  const scale = (w: number, h: number) => Math.min(1, window.width / w, window.height / (h + TOPBAR_H));

  /** The better of with and without the color pad for one arrangement. */
  const arrange = (rows: 1 | 2, w: number, h: number): Fit => {
    const bare = scale(w, h);
    // Two rows each carry a pad.
    const padded = scale(w, h + rows * COLOR_PAD_H);
    // Keep the pad unless it costs more than a tenth of the size.
    return padded >= bare * 0.9
      ? { zoom: padded, rows, colorPad: true }
      : { zoom: bare, rows, colorPad: false };
  };

  const one = arrange(1, oneWide, ONE_ROW_H);
  const two = arrange(2, twoWide, TWO_ROWS_H);
  const best = one.zoom >= ONE_ROW_ZOOM || one.zoom >= two.zoom ? one : two;
  return { ...best, zoom: Math.max(MIN_ZOOM, Math.floor(best.zoom * 100) / 100) };
}
