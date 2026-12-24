// The OpenGL functions of the g1-gpu web backend (`src/sys/web.rs`), on WebGL 2. Objects get
// integer names, as in OpenGL; a name of 0 is no object.

const TEXTURE_2D = 0x0de1;
const FRAMEBUFFER = 0x8d40;
const COLOR_ATTACHMENT0 = 0x8ce0;
const PIXEL_PACK_BUFFER = 0x88eb;
const PIXEL_UNPACK_BUFFER = 0x88ec;
const FRAMEBUFFER_SRGB = 0x8db9;
const INFO_LOG_LENGTH = 0x8b84;
const RENDERER = 0x1f01;
const MAJOR_VERSION = 0x821b;
const MINOR_VERSION = 0x821c;
const CONTEXT_LOST = 0x9242;
const RGBA = 0x1908;
const UNSIGNED_BYTE = 0x1401;

const CHANNELS = { 0x1908: 4, 0x8227: 2, 0x1903: 1, 0x8d94: 1, 0x1902: 1 };
const ARRAYS = { 0x1401: Uint8Array, 0x140b: Uint16Array, 0x1406: Float32Array, 0x1405: Uint32Array };

// The names of one context's objects.
class Context {
  constructor(gl, page) {
    this.gl = gl;
    this.page = page;
    this.objects = [null];
    this.free = [];
    this.locations = [];
    // Texture sizes by level, which WebGL doesn't tell.
    this.sizes = new Map();
    this.unit = 0;
    this.textures = [];
    this.packing = false;
    this.unpacking = false;
  }

  add(object) {
    const name = this.free.pop() ?? this.objects.length;
    this.objects[name] = object;
    return name;
  }

  take(name) {
    const object = this.objects[name];
    if (name !== 0 && object) {
      this.objects[name] = null;
      this.free.push(name);
    }
    return object;
  }
}

/// The `g1_gpu` imports of a program that draws to `canvas`; `memory` returns its memory's buffer.
export function gpuImports(canvas, memory) {
  const contexts = [null];
  const lost = new Set();
  let current;
  let gl;

  const u32 = (pointer, length) => new Uint32Array(memory(), pointer, length);
  const i32 = (pointer) => new Int32Array(memory(), pointer, 1);
  const f32 = (pointer, length) => new Float32Array(memory(), pointer, length);
  const bytes = (pointer, length) => new Uint8Array(memory(), pointer, length);
  const object = (name) => current.objects[name] ?? null;
  const text = (pointer) => {
    const rest = new Uint8Array(memory(), pointer);
    return new TextDecoder().decode(rest.subarray(0, rest.indexOf(0)));
  };
  const writeText = (string, pointer, capacity) => {
    const encoded = new TextEncoder().encode(string ?? "").subarray(0, capacity);
    bytes(pointer, encoded.length).set(encoded);
    return encoded.length;
  };
  const generate = (make) => (count, names) => {
    for (let i = 0; i < count; i++) {
      const name = current.add(make());
      u32(names, count)[i] = name;
    }
  };
  const remove = (drop) => (count, names) => {
    for (const name of [...u32(names, count)]) drop(current.take(name));
  };
  /// `length` texels at `pointer`, as WebGL takes them.
  const texels = (pointer, count, type) => {
    const Texels = ARRAYS[type];
    const aligned = pointer % Texels.BYTES_PER_ELEMENT === 0;
    return aligned
      ? new Texels(memory(), pointer, count)
      : new Texels(memory().slice(pointer, pointer + count * Texels.BYTES_PER_ELEMENT));
  };
  const status = (get, log) => (name, what, out) => {
    const subject = object(name);
    i32(out)[0] =
      what === INFO_LOG_LENGTH
        ? new TextEncoder().encode(log(subject) ?? "").length
        : Number(get(subject, what));
  };
  const logTo = (log) => (name, capacity, length, out) => {
    const written = writeText(log(object(name)), out, capacity);
    if (length) i32(length)[0] = written;
  };

  return {
    open_context(page) {
      if (page && contexts.some((context) => context?.page)) return 0;
      const surface = page ? canvas : new OffscreenCanvas(1, 1);
      const made = surface.getContext("webgl2", {
        alpha: true,
        antialias: false,
        depth: false,
        stencil: false,
        powerPreference: "high-performance",
      });
      if (!made || made.isContextLost()) return 0;
      for (const extension of ["EXT_color_buffer_float", "OES_texture_float_linear"]) {
        made.getExtension(extension);
      }
      contexts.push(new Context(made, Boolean(page)));
      return contexts.length - 1;
    },
    close_context(id) {
      const closing = contexts[id];
      contexts[id] = null;
      if (closing.page) return;
      closing.gl.getExtension("WEBGL_lose_context")?.loseContext();
    },
    make_current(id) {
      current = contexts[id];
      gl = current.gl;
      if (gl.isContextLost()) lost.add(id);
      // The objects of a context that was lost don't come back with it.
      return !lost.has(id);
    },
    page_context: () => Math.max(0, contexts.findIndex((context) => context?.page)),
    resize_canvas(width, height) {
      if (canvas.width !== width) canvas.width = width;
      if (canvas.height !== height) canvas.height = height;
    },
    canvas_width: () => canvas.width,
    canvas_height: () => canvas.height,
    get_string(name, out, capacity) {
      const unmasked = name === RENDERER && gl.getExtension("WEBGL_debug_renderer_info");
      const value = gl.getParameter(unmasked ? unmasked.UNMASKED_RENDERER_WEBGL : name);
      return writeText(String(value), out, capacity);
    },

    // Asking WebGL for an error waits for everything drawn so far, so only a lost context counts.
    glGetError: () => (gl.isContextLost() ? CONTEXT_LOST : 0),
    glGetIntegerv(name, out) {
      const version = name === MAJOR_VERSION || name === MINOR_VERSION;
      i32(out)[0] = version ? 3 : Number(gl.getParameter(name));
    },
    glGetIntegeri_v(name, index, out) {
      i32(out)[0] = Number(gl.getIndexedParameter(name, index));
    },
    glEnable(what) {
      // Always on in WebGL.
      if (what !== FRAMEBUFFER_SRGB) gl.enable(what);
    },
    glDisable: (what) => gl.disable(what),
    glEnablei: (what) => gl.enable(what),
    glDisablei: (what) => gl.disable(what),
    glPixelStorei: (name, value) => gl.pixelStorei(name, value),
    glFlush: () => gl.flush(),
    glFinish: () => gl.finish(),
    glFenceSync: (condition, flags) => current.add(gl.fenceSync(condition, flags)),
    glClientWaitSync: (sync, flags) => gl.clientWaitSync(object(sync), flags, 0),
    glDeleteSync: (sync) => gl.deleteSync(current.take(sync)),

    glGenBuffers: generate(() => gl.createBuffer()),
    glDeleteBuffers: remove((buffer) => gl.deleteBuffer(buffer)),
    glBufferData(target, size, data, usage) {
      if (data) gl.bufferData(target, bytes(data, size), usage);
      else gl.bufferData(target, size, usage);
    },
    glBufferSubData: (target, offset, size, data) => gl.bufferSubData(target, offset, bytes(data, size)),
    glGetBufferSubData: (target, offset, size, out) => gl.getBufferSubData(target, offset, bytes(out, size)),
    glCopyBufferSubData: (from, to, source, target, size) => gl.copyBufferSubData(from, to, source, target, size),
    glBindBuffer(target, name) {
      if (target === PIXEL_PACK_BUFFER) current.packing = name !== 0;
      if (target === PIXEL_UNPACK_BUFFER) current.unpacking = name !== 0;
      gl.bindBuffer(target, object(name));
    },
    glBindBufferRange: (target, index, name, offset, size) =>
      gl.bindBufferRange(target, index, object(name), offset, size),

    glGenTextures: generate(() => gl.createTexture()),
    glDeleteTextures: remove((texture) => {
      current.sizes.delete(texture);
      gl.deleteTexture(texture);
    }),
    glActiveTexture(unit) {
      current.unit = unit;
      gl.activeTexture(unit);
    },
    glBindTexture(target, name) {
      current.textures[current.unit] = object(name);
      gl.bindTexture(target, object(name));
    },
    glTexParameteri: (target, name, value) => gl.texParameteri(target, name, value),
    glTexImage2D(target, level, internal, width, height, border, format, type, data) {
      const texture = current.textures[current.unit];
      const sizes = current.sizes.get(texture) ?? [];
      sizes[level] = [width, height];
      current.sizes.set(texture, sizes);
      const pixels = data ? texels(data, width * height * CHANNELS[format], type) : null;
      gl.texImage2D(target, level, internal, width, height, border, format, type, pixels);
    },
    glTexSubImage2D(target, level, x, y, width, height, format, type, data) {
      const pixels = current.unpacking ? data : texels(data, width * height * CHANNELS[format], type);
      gl.texSubImage2D(target, level, x, y, width, height, format, type, pixels);
    },
    glGetTexImage(target, level, format, type, out) {
      const texture = current.textures[current.unit];
      const [width, height] = current.sizes.get(texture)[level];
      const framebuffer = gl.createFramebuffer();
      gl.bindFramebuffer(FRAMEBUFFER, framebuffer);
      gl.framebufferTexture2D(FRAMEBUFFER, COLOR_ATTACHMENT0, target, texture, level);
      const channels = CHANNELS[format];
      if (current.packing) {
        gl.readPixels(0, 0, width, height, format, type, out);
      } else if (type === UNSIGNED_BYTE && channels < 4) {
        // Browsers only have to read all four channels.
        const all = new Uint8Array(width * height * 4);
        gl.readPixels(0, 0, width, height, RGBA, type, all);
        const some = bytes(out, width * height * channels);
        for (let i = 0; i < some.length; i++) some[i] = all[Math.floor(i / channels) * 4 + (i % channels)];
      } else {
        const pixels = new ARRAYS[type](width * height * channels);
        gl.readPixels(0, 0, width, height, format, type, pixels);
        bytes(out, pixels.byteLength).set(new Uint8Array(pixels.buffer));
      }
      gl.bindFramebuffer(FRAMEBUFFER, null);
      gl.deleteFramebuffer(framebuffer);
    },

    glGenSamplers: generate(() => gl.createSampler()),
    glDeleteSamplers: remove((sampler) => gl.deleteSampler(sampler)),
    glSamplerParameteri: (name, parameter, value) => gl.samplerParameteri(object(name), parameter, value),
    glSamplerParameterf: (name, parameter, value) => gl.samplerParameterf(object(name), parameter, value),
    glBindSampler: (unit, name) => gl.bindSampler(unit, object(name)),

    glCreateShader: (stage) => current.add(gl.createShader(stage)),
    glShaderSource(name, count, strings, lengths) {
      const parts = [...u32(strings, count)].map((pointer, i) => bytes(pointer, u32(lengths, count)[i]));
      gl.shaderSource(object(name), parts.map((part) => new TextDecoder().decode(part)).join(""));
    },
    glCompileShader: (name) => gl.compileShader(object(name)),
    glGetShaderiv: status((shader, what) => gl.getShaderParameter(shader, what), (shader) => gl.getShaderInfoLog(shader)),
    glGetShaderInfoLog: logTo((shader) => gl.getShaderInfoLog(shader)),
    glDeleteShader: (name) => gl.deleteShader(current.take(name)),
    glCreateProgram: () => current.add(gl.createProgram()),
    glAttachShader: (program, shader) => gl.attachShader(object(program), object(shader)),
    glLinkProgram: (name) => gl.linkProgram(object(name)),
    glGetProgramiv: status((program, what) => gl.getProgramParameter(program, what), (program) => gl.getProgramInfoLog(program)),
    glGetProgramInfoLog: logTo((program) => gl.getProgramInfoLog(program)),
    glDeleteProgram: (name) => gl.deleteProgram(current.take(name)),
    glUseProgram: (name) => gl.useProgram(object(name)),
    glGetUniformLocation(program, name) {
      const location = gl.getUniformLocation(object(program), text(name));
      return location ? current.locations.push(location) - 1 : -1;
    },
    glUniform1i: (location, value) => gl.uniform1i(current.locations[location] ?? null, value),
    glUniform1ui: (location, value) => gl.uniform1ui(current.locations[location] ?? null, value >>> 0),
    glGetUniformBlockIndex: (program, name) => gl.getUniformBlockIndex(object(program), text(name)),
    glUniformBlockBinding: (program, index, slot) => gl.uniformBlockBinding(object(program), index, slot),

    glGenVertexArrays: generate(() => gl.createVertexArray()),
    glDeleteVertexArrays: remove((array) => gl.deleteVertexArray(array)),
    glBindVertexArray: (name) => gl.bindVertexArray(object(name)),
    glEnableVertexAttribArray: (location) => gl.enableVertexAttribArray(location),
    glVertexAttribPointer: (location, size, type, normalized, stride, offset) =>
      gl.vertexAttribPointer(location, size, type, Boolean(normalized), stride, offset),
    glVertexAttribIPointer: (location, size, type, stride, offset) =>
      gl.vertexAttribIPointer(location, size, type, stride, offset),
    glVertexAttribDivisor: (location, divisor) => gl.vertexAttribDivisor(location, divisor),

    glGenFramebuffers: generate(() => gl.createFramebuffer()),
    glDeleteFramebuffers: remove((framebuffer) => gl.deleteFramebuffer(framebuffer)),
    glBindFramebuffer: (target, name) => gl.bindFramebuffer(target, object(name)),
    glFramebufferTexture: (target, attachment, name, level) =>
      gl.framebufferTexture2D(target, attachment, TEXTURE_2D, object(name), level),
    glDrawBuffers: (count, buffers) => gl.drawBuffers([...u32(buffers, count)]),
    glReadBuffer: (buffer) => gl.readBuffer(buffer),
    glClearBufferfv: (buffer, index, value) => gl.clearBufferfv(buffer, index, f32(value, buffer === 0x1800 ? 4 : 1)),
    glClearBufferuiv: (buffer, index, value) => gl.clearBufferuiv(buffer, index, u32(value, 4)),
    glBlitFramebuffer: (...where) => gl.blitFramebuffer(...where),

    glDepthRange: (near, far) => gl.depthRange(near, far),
    glScissor: (x, y, width, height) => gl.scissor(x, y, width, height),
    glCullFace: (face) => gl.cullFace(face),
    glFrontFace: (winding) => gl.frontFace(winding),
    glDepthMask: (write) => gl.depthMask(Boolean(write)),
    glDepthFunc: (compare) => gl.depthFunc(compare),
    glViewport: (x, y, width, height) => gl.viewport(x, y, width, height),
    glBlendFuncSeparate: (...factors) => gl.blendFuncSeparate(...factors),
    glDrawArraysInstanced: (mode, first, count, instances) => gl.drawArraysInstanced(mode, first, count, instances),
    // The backend rejects draws whose last argument, the vertex offset, isn't 0.
    glDrawElementsInstancedBaseVertex: (mode, count, type, offset, instances) =>
      gl.drawElementsInstanced(mode, count, type, offset, instances),
  };
}
