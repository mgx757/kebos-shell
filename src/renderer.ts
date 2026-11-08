import type { Terminal } from '@xterm/xterm';
import { WebglAddon } from '@xterm/addon-webgl';
import { api } from './api';

/** Chromium drops the oldest WebGL context past about 16; four panels is the most shown. */
export const MAX_WEBGL_TERMINALS = 4;

let inUse = 0;
let reported = false;

/** The reason is logged once per run, however many terminals fall back. */
function reportFallback(reason: string) {
  if (reported) return;
  reported = true;
  api.logRendererFallback(reason).catch(() => {});
}

/**
 * Draws a terminal with WebGL. Returns a function that goes back to the DOM
 * renderer, or `null` when no context is free or creation fails. If the context
 * is lost later, the terminal falls back by itself.
 */
export function enableWebgl(term: Terminal): (() => void) | null {
  if (inUse >= MAX_WEBGL_TERMINALS) return null;
  let addon: WebglAddon | null = null;
  const release = () => {
    if (!addon) return;
    const current = addon;
    addon = null;
    inUse -= 1;
    try {
      current.dispose();
    } catch {
      // The terminal was disposed first, which already freed the addon.
    }
  };
  try {
    addon = new WebglAddon();
    inUse += 1;
    addon.onContextLoss(() => {
      reportFallback('WebGL context lost');
      release();
    });
    term.loadAddon(addon);
  } catch (error) {
    reportFallback(
      `WebGL could not start: ${error instanceof Error ? error.message : String(error)}`,
    );
    release();
    return null;
  }
  return release;
}
