// Draws a frame from the list of shapes that the game made in its memory. With WebGL that is
// one call for all of them, however many there are. `Shape` in runtime.c has the same layout.
const SHAPE = 12, ATLAS = 4096, [RECT, CIRCLE, PIE, LINE, PICTURE, TEXT] = [0, 1, 2, 3, 4, 5];
const FONT = "600 100px system-ui, sans-serif";
function hardwareContext() {
  const context = canvas.getContext("webgl2", {
    alpha: false, antialias: false, desynchronized: true, failIfMajorPerformanceCaveat: true
  });
  if (!context) return null;
  // Some browsers still offer a software implementation with this flag.
  const info = context.getExtension("WEBGL_debug_renderer_info");
  const renderer = context.getParameter(info ? info.UNMASKED_RENDERER_WEBGL : context.RENDERER);
  if (!/SwiftShader|llvmpipe|softpipe|lavapipe|software rasterizer|Microsoft Basic Render Driver/i.test(renderer)) return context;
  // A canvas that has accepted WebGL cannot also provide a 2D context.
  // Keep its attributes and replace it before input handlers are attached.
  const fresh = canvas.cloneNode(false);
  canvas.replaceWith(fresh);
  canvas = fresh;
  context.getExtension("WEBGL_lose_context")?.loseContext();
  return null;
}
const gl = {{WEBGL}} && hardwareContext();
const g = gl ? null : canvas.getContext("2d");
let scale = 1, ready = false;

// Pictures and texts that were drawn before, all in one texture. Rows are filled from the left.
const atlas = Object.assign(document.createElement("canvas"), { width: 1, height: 1 }), a = atlas.getContext("2d", { willReadFrequently: true });
let spots = new Map(), row = { x: 0, y: 0, h: 0 }, full = false;
function forget() {
  spots = new Map();
  row = { x: 0, y: 0, h: 0 };
  full = false;
  wasm?.forget();
}
function place(key, w, h, paint) {
  let spot = spots.get(key);
  if (spot) return spot;
  w = Math.min(Math.ceil(w), ATLAS - 2);
  h = Math.min(Math.ceil(h), ATLAS - 2);
  if (row.x + w + 2 > ATLAS) row = { x: 0, y: row.y + row.h, h: 0 };
  // The texture starts empty with the next frame, and until then this isn't drawn.
  if (row.y + h + 2 > ATLAS) { full = true; return [0, 0, 0, 0]; }
  if (atlas.width < w + 2 || atlas.height < h + 2) { atlas.width = Math.max(atlas.width, w + 2); atlas.height = Math.max(atlas.height, h + 2); }
  a.setTransform(1, 0, 0, 1, 0, 0);
  a.clearRect(0, 0, w + 2, h + 2);
  a.translate(1, 1);
  paint(w, h);
  gl.texSubImage2D(gl.TEXTURE_2D, 0, row.x, row.y, w + 2, h + 2, gl.RGBA, gl.UNSIGNED_BYTE, atlas);
  spot = [row.x + 1, row.y + 1, w, h];
  row.x += w + 2;
  row.h = Math.max(row.h, h + 2);
  spots.set(key, spot);
  return spot;
}
const names = [];
const widths = new Map();
a.font = FONT;
Object.assign(env, {
  find_picture(p, n, size, spot) {
    const name = read(p, n), picture = pictures.get(name);
    if (!picture) throw new Error(`there is no picture \`${name}\` in the game's folder`);
    const out = new Uint16Array(wasm.memory.buffer, spot, 4), { image } = picture;
    if (!gl) return void (out[0] = names.push(name) - 1);
    const k = Math.min(size * scale, 2048) / Math.max(image.width, image.height);
    out.set(place(`${size} ${name}`, image.width * k, image.height * k, (w, h) => a.drawImage(image, 0, 0, w, h)));
  },
  find_text(p, n, size, spot, shape) {
    const text = read(p, n), out = new Uint16Array(wasm.memory.buffer, spot, 4), box = new Float32Array(wasm.memory.buffer, shape, 2);
    if (!gl) { box[1] = size; return void (out[0] = names.push(text) - 1); }
    let width = widths.get(text);
    if (width === undefined) {
      a.font = FONT;
      if (widths.size > 5000) widths.clear();
      widths.set(text, width = a.measureText(text).width / 100 + 0.2);
    }
    // Texts that grow or shrink are made in steps, and stretched in between.
    const real = Math.min(Math.max(4, 1.15 ** Math.ceil(Math.log(size * scale) / Math.log(1.15))), 1000), h = real * 1.5;
    box[0] = width * size;
    box[1] = 1.5 * size;
    out.set(place(`${real} ${text}`, width * real, h, (w, h) => {
      a.font = FONT.replace("100", real);
      a.textAlign = "center";
      a.textBaseline = "middle";
      a.fillStyle = "#fff";
      a.fillText(text, w / 2, h / 2);
    }));
  },
  frame(at, count, background) { (gl ? drawShapes : drawPlain)(at, count, background); },
});

let program, buffer, room = 0;
function prepare() {
  const shader = (type, text) => {
    const s = gl.createShader(type);
    gl.shaderSource(s, "#version 300 es\nprecision highp float;\n" + text);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) throw new Error(gl.getShaderInfoLog(s));
    return s;
  };
  program = gl.createProgram();
  gl.attachShader(program, shader(gl.VERTEX_SHADER, `
    layout(location=0) in vec4 box;
    layout(location=1) in vec3 turned;
    layout(location=2) in vec4 paint;
    layout(location=3) in vec4 spot;
    layout(location=4) in uint kind_;
    uniform vec2 size;
    uniform float scale;
    out vec2 at, texel;
    flat out vec2 half_, more;
    flat out vec4 color;
    flat out uint kind;
    void main() {
      vec2 corner = vec2(gl_VertexID & 1, gl_VertexID >> 1) - 0.5;
      half_ = abs(box.zw) * 0.5;
      // Room for the soft edge.
      vec2 full = box.zw + (kind_ >= 4u ? 0.0 : 2.0 / scale);
      at = corner * full;
      float s = sin(turned.x), c = cos(turned.x);
      vec2 p = box.xy + vec2(at.x * c - at.y * s, at.x * s + at.y * c);
      gl_Position = vec4(p.x / size.x * 2.0 - 1.0, 1.0 - p.y / size.y * 2.0, 0, 1);
      texel = (spot.xy + (corner + 0.5) * spot.zw) / ${ATLAS}.0;
      more = turned.yz;
      color = vec4(paint.bgr, 1.0 - paint.a);
      kind = kind_;
    }`));
  gl.attachShader(program, shader(gl.FRAGMENT_SHADER, `
    in vec2 at, texel;
    flat in vec2 half_, more;
    flat in vec4 color;
    flat in uint kind;
    uniform float scale;
    uniform sampler2D pictures;
    out vec4 result;
    void main() {
      float cover;
      if (kind >= 4u) {
        vec4 t = texture(pictures, texel);
        result = kind == 4u ? t : vec4(color.rgb, 1) * (t.a * color.a);
        return;
      }
      if (kind == 0u) {
        vec2 d = clamp((half_ - abs(at)) * scale + 0.5, 0.0, 1.0);
        cover = d.x * d.y;
      } else {
        float from = kind == 3u ? length(vec2(max(abs(at.x) - (half_.x - half_.y), 0.0), at.y)) : length(at);
        cover = clamp((half_.y - from) * scale + 0.5, 0.0, 1.0);
        if (kind == 2u) {
          // How far this is behind the nearest straight edge.
          vec2 p = vec2(at.x, abs(at.y));
          float side = p.x * sin(more.x) - p.y * cos(more.x);
          if (more.x < 1.5708 && p.x * cos(more.x) + p.y * sin(more.x) < 0.0) side = -1e3;
          if (more.x > 1.5708 && p.x * cos(more.x) + p.y * sin(more.x) < 0.0) side = 1e3;
          cover *= clamp(side * scale + 0.5, 0.0, 1.0);
        }
      }
      result = vec4(color.rgb, 1) * (color.a * cover);
    }`));
  gl.linkProgram(program);
  if (!gl.getProgramParameter(program, gl.LINK_STATUS) && !gl.isContextLost()) throw new Error(gl.getProgramInfoLog(program));
  gl.useProgram(program);
  gl.bindBuffer(gl.ARRAY_BUFFER, buffer = gl.createBuffer());
  room = 0;
  const part = (at, count, type, normal, from) => {
    gl.enableVertexAttribArray(at);
    gl.vertexAttribDivisor(at, 1);
    gl.vertexAttribPointer(at, count, type, normal, 4 * SHAPE, from);
  };
  part(0, 4, gl.FLOAT, false, 0);
  part(1, 3, gl.FLOAT, false, 16);
  part(2, 4, gl.UNSIGNED_BYTE, true, 28);
  part(3, 4, gl.UNSIGNED_SHORT, false, 32);
  gl.enableVertexAttribArray(4);
  gl.vertexAttribDivisor(4, 1);
  gl.vertexAttribIPointer(4, 1, gl.UNSIGNED_INT, 4 * SHAPE, 40);
  gl.bindTexture(gl.TEXTURE_2D, gl.createTexture());
  gl.texStorage2D(gl.TEXTURE_2D, 1, gl.RGBA8, ATLAS, ATLAS);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
  gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, true);
  gl.enable(gl.BLEND);
  gl.blendFunc(gl.ONE, gl.ONE_MINUS_SRC_ALPHA);
  forget();
  ready = true;
}
if (gl) {
  prepare();
  canvas.addEventListener("webglcontextlost", e => { ready = false; e.preventDefault(); });
  canvas.addEventListener("webglcontextrestored", prepare);
}
function drawShapes(at, count, background) {
  if (!ready) return;
  const bytes = 4 * SHAPE * count;
  if (bytes > room) gl.bufferData(gl.ARRAY_BUFFER, room = bytes * 2, gl.STREAM_DRAW);
  gl.bufferSubData(gl.ARRAY_BUFFER, 0, new Uint8Array(wasm.memory.buffer, at, bytes));
  gl.viewport(0, 0, canvas.width, canvas.height);
  gl.uniform2f(gl.getUniformLocation(program, "size"), WIDTH, HEIGHT);
  gl.uniform1f(gl.getUniformLocation(program, "scale"), scale);
  gl.clearColor((background >> 16 & 255) / 255, (background >> 8 & 255) / 255, (background & 255) / 255, 1);
  gl.clear(gl.COLOR_BUFFER_BIT);
  gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
  if (full) forget();
}

// Without WebGL, the shapes are drawn one after the other.
function drawPlain(at, count, background) {
  const f = new Float32Array(wasm.memory.buffer, at, SHAPE * count), u = new Uint32Array(f.buffer, at, SHAPE * count), s = new Uint16Array(f.buffer, at, 2 * SHAPE * count);
  g.setTransform(canvas.width / WIDTH, 0, 0, canvas.height / HEIGHT, 0, 0);
  g.fillStyle = color(background);
  g.fillRect(0, 0, WIDTH, HEIGHT);
  g.textAlign = "center";
  g.textBaseline = "middle";
  g.lineCap = "round";
  for (let k = 0; k < SHAPE * count; k += SHAPE) {
    const x = f[k], y = f[k + 1], w = f[k + 2], h = f[k + 3], turn = f[k + 4], more = f[k + 5];
    g.fillStyle = color(u[k + 7]);
    switch (u[k + 10]) {
      case RECT: g.fillRect(x - w / 2, y - h / 2, w, h); break;
      case CIRCLE: g.beginPath(); g.arc(x, y, w / 2, 0, 7); g.fill(); break;
      case PIE: g.beginPath(); g.moveTo(x, y); g.arc(x, y, w / 2, turn - more, turn + more); g.fill(); break;
      case LINE: {
        const dx = Math.cos(turn) * (w - h) / 2, dy = Math.sin(turn) * (w - h) / 2;
        g.strokeStyle = g.fillStyle;
        g.lineWidth = h;
        g.beginPath(); g.moveTo(x - dx, y - dy); g.lineTo(x + dx + 0.001, y + dy); g.stroke();
        break;
      }
      case PICTURE:
        g.save();
        g.translate(x, y);
        g.rotate(turn);
        g.drawImage(pictures.get(names[s[2 * k + 16]]).image, -w / 2, -h / 2, w, h);
        g.restore();
        break;
      case TEXT: g.font = FONT.replace("100", h); g.fillText(names[s[2 * k + 16]], x, y);
    }
  }
  names.length = 0;
  wasm.forget();
}
