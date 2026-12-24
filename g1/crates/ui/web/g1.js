// The page's half of the g1-ui browser driver (`src/sys/web.rs`): it loads the program, owns the
// canvas, passes events on and calls for frames when they are due.

import { gpuImports } from "./g1-gpu.js";

const TITLE = 0;
const CURSOR = 1;
const COPY = 2;
const ERROR = 3;
const CLOSED = -2;

// Shortcuts with Ctrl or Cmd that stay the browser's.
const BROWSER_KEYS = /^(Key[CVXRTWNLIJ]|Digit\d|Equal|Minus)$/;

class Started extends Error {}

/// Runs the program at `url` in `canvas`, which keeps the size the page's CSS gives it.
/// Resolves to its exports once it shows its view.
export async function run(url, canvas) {
  const typing = typingField(canvas);
  let wasm;
  let size = [0, 0];
  let requested = 0;
  let timer = 0;
  let stopped = false;
  let context;

  const view = (pointer, length) => new Uint8Array(wasm.memory.buffer, pointer, length);
  const read = (pointer, length) => new TextDecoder().decode(view(pointer, length));

  /// Writes `text` where the program reads it and returns its length.
  const write = (text) => {
    const bytes = new TextEncoder().encode(text);
    const pointer = wasm.g1_ui_text(bytes.length);
    view(pointer, bytes.length).set(bytes);
    return bytes.length;
  };

  const wake = () => {
    if (!requested && !stopped) requested = requestAnimationFrame(frame);
  };

  const frame = (now) => {
    requested = 0;
    clearTimeout(timer);
    if (!wasm || size[0] === 0 || size[1] === 0) return;
    const wait = call(() => wasm.g1_ui_frame(now, size[0], size[1], devicePixelRatio));
    if (wait === CLOSED) stopped = true;
    else if (wait === 0) wake();
    else if (wait > 0) timer = setTimeout(wake, Math.min(wait, 0x7fffffff));
  };

  /// Calls into the program, which can't be used again after it panicked.
  const call = (f) => {
    if (stopped) return CLOSED;
    try {
      return f();
    } catch (error) {
      stopped = true;
      throw error;
    }
  };

  const send = (f) => {
    call(f);
    wake();
  };

  const imports = {
    start() {
      throw new Started();
    },
    wake,
    // Only programs without WebGL draw this way; a canvas can't do both.
    present(pointer, width, height) {
      if (canvas.width !== width || canvas.height !== height) [canvas.width, canvas.height] = [width, height];
      context ??= canvas.getContext("2d", { alpha: false });
      const pixels = new Uint8ClampedArray(wasm.memory.buffer, pointer, width * height * 4);
      context.putImageData(new ImageData(pixels, width, height), 0, 0);
    },
    say(kind, pointer, length) {
      const text = read(pointer, length);
      if (kind === TITLE) document.title = text;
      else if (kind === CURSOR) canvas.style.cursor = text;
      else if (kind === COPY) navigator.clipboard?.writeText(text).catch(() => {});
      else if (kind === ERROR) console.error(text);
    },
  };

  const { instance } = await WebAssembly.instantiateStreaming(fetch(url), {
    g1_ui: imports,
    g1_gpu: gpuImports(canvas, () => wasm.memory.buffer),
  });
  wasm = instance.exports;
  try {
    const code = wasm.main(0, 0);
    if (code !== 0) console.error(`main failed with exit code ${code}`);
    return wasm;
  } catch (error) {
    if (!(error instanceof Started)) throw error;
  }

  new ResizeObserver(([entry]) => {
    const css = entry.contentBoxSize[0];
    const scaled = [css.inlineSize, css.blockSize].map((side) => side * devicePixelRatio);
    const box = entry.devicePixelContentBoxSize?.[0];
    const exact = box && [box.inlineSize, box.blockSize];
    // Browsers that simulate another pixel ratio leave the exact size as it was.
    const agrees = exact?.every((side, i) => Math.abs(side - scaled[i]) < 2);
    size = agrees ? exact : scaled.map(Math.round);
    wake();
  }).observe(canvas);

  // Without this the browser never gives a lost context back.
  canvas.addEventListener("webglcontextlost", (event) => event.preventDefault());
  canvas.addEventListener("webglcontextrestored", wake);

  const move = (event) => {
    const box = canvas.getBoundingClientRect();
    const x = (event.clientX - box.left) * devicePixelRatio;
    const y = (event.clientY - box.top) * devicePixelRatio;
    send(() => wasm.g1_ui_pointer(x, y));
  };
  canvas.addEventListener("pointermove", move);
  canvas.addEventListener("pointerdown", (event) => {
    canvas.setPointerCapture(event.pointerId);
    typing.focus({ preventScroll: true });
    move(event);
  });
  canvas.addEventListener("pointerleave", (event) => {
    if (!event.buttons) send(() => wasm.g1_ui_pointer(-1, -1));
  });
  // Pointer events report only the first button pressed and the last one released.
  canvas.addEventListener("mousedown", (event) => {
    event.preventDefault();
    send(() => wasm.g1_ui_button(event.button, true));
  });
  addEventListener("mouseup", (event) => send(() => wasm.g1_ui_button(event.button, false)));
  canvas.addEventListener("contextmenu", (event) => event.preventDefault());
  canvas.addEventListener(
    "wheel",
    (event) => {
      if (event.ctrlKey) return;
      event.preventDefault();
      const unit = [1, 40, canvas.clientHeight][event.deltaMode];
      send(() => wasm.g1_ui_scroll(event.deltaX * unit, event.deltaY * unit));
    },
    { passive: false },
  );

  typing.addEventListener("keydown", (event) => {
    if (event.isComposing) return;
    const command = event.ctrlKey || event.metaKey;
    const altGr = event.getModifierState("AltGraph");
    if (event.code === "Tab" || (command && !altGr && !BROWSER_KEYS.test(event.code))) {
      event.preventDefault();
    }
    send(() => wasm.g1_ui_key(write(event.code), true, event.repeat));
  });
  typing.addEventListener("keyup", (event) => {
    send(() => wasm.g1_ui_key(write(event.code), false, false));
  });
  const typed = () => {
    const text = typing.value.replace(/[\x00-\x1f\x7f]/g, "");
    typing.value = "";
    if (text) send(() => wasm.g1_ui_typed(write(text)));
  };
  typing.addEventListener("input", (event) => {
    if (!event.isComposing) typed();
  });
  typing.addEventListener("compositionend", typed);
  typing.addEventListener("paste", (event) => {
    event.preventDefault();
    const text = event.clipboardData.getData("text/plain");
    if (text) send(() => wasm.g1_ui_pasted(write(text)));
  });
  typing.addEventListener("focus", () => send(() => wasm.g1_ui_focused(true)));
  typing.addEventListener("blur", () => send(() => wasm.g1_ui_focused(false)));
  typing.focus({ preventScroll: true });
  return wasm;
}

/// An invisible field over the canvas that has the keyboard, so that dead keys and input methods
/// write text the way they do in any other field.
function typingField(canvas) {
  const field = document.createElement("textarea");
  field.setAttribute("aria-label", "Keyboard input");
  field.autocapitalize = "off";
  field.autocomplete = "off";
  field.spellcheck = false;
  field.tabIndex = -1;
  field.style.cssText =
    "position:fixed;left:0;top:0;width:1px;height:1px;padding:0;border:0;opacity:0;pointer-events:none;resize:none";
  canvas.after(field);
  return field;
}
