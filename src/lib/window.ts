/** Window chrome helpers — no-ops outside Tauri so the browser mock works. */
import { IS_TAURI } from "./ipc";

async function win() {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  return getCurrentWindow();
}

/** Compositor-native move — correct on both Wayland (xdg-toplevel) and X11. */
export async function startDragging(): Promise<void> {
  if (IS_TAURI) await (await win()).startDragging();
}

export async function minimize(): Promise<void> {
  if (IS_TAURI) await (await win()).minimize();
}

export async function close(): Promise<void> {
  if (IS_TAURI) await (await win()).close();
}

/** Window content size in logical px, unaffected by page zoom. */
export async function windowSize(): Promise<{ width: number; height: number }> {
  if (!IS_TAURI) return { width: window.innerWidth, height: window.innerHeight };
  const w = await win();
  const [size, scale] = await Promise.all([w.innerSize(), w.scaleFactor()]);
  return { width: size.width / scale, height: size.height / scale };
}

export async function onWindowResize(cb: () => void): Promise<void> {
  if (IS_TAURI) await (await win()).onResized(cb);
  else window.addEventListener("resize", cb);
}

export async function setPageZoom(zoom: number): Promise<void> {
  if (IS_TAURI) {
    const { getCurrentWebview } = await import("@tauri-apps/api/webview");
    await getCurrentWebview().setZoom(zoom);
  } else {
    document.documentElement.style.setProperty("zoom", String(zoom));
  }
}
