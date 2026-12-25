// Swarm: stay alive while thousands of bugs come for you.
//
// Move with a finger, the mouse button, WASD or the arrows. The ship shoots by itself, at
// whatever is near. Every bug keeps its distance from its neighbours, so this is also a
// test of how much a game can have on screen.
const TITLE = "Swarm"
const WIDTH = 900
const HEIGHT = 560
const W = 900.0
const H = 560.0
const MOST = 20_000

const CELL = 12.0
const COLUMNS = 77      // One more than fits, on both sides.
const ROWS = 49



function start() {
  return {
    x: W / 2, y: H / 2, vx: 0, vy: 0, health: 100, bugs: [], shots: [], sparks: [],
    time: 0, reload: 0, over: 0, killed: 0, made: 0,
  }
}

function cellOf(x, y) {
  const cx = Math.floor(clamp(x / CELL + 1, 0, COLUMNS - 1))
  const cy = Math.floor(clamp(y / CELL + 1, 0, ROWS - 1))
  return cy * COLUMNS + cx
}

// Which bugs are in each cell: those of cell c are order[first[c]] up to order[first[c + 1]].
function sortIntoCells(bugs) {
  const cells = bugs.map(b => cellOf(b.x, b.y))
  let first = []
  for (let c = 0; c < COLUMNS * ROWS + 1; c++) first.push(0);
  for (const c of cells) first[c + 1] += 1
  for (let c = 0; c < COLUMNS * ROWS; c++) first[c + 1] += first[c]
  let next = first.slice()
  let order = cells.slice()
  for (let i = 0; i < cells.length; i++) {
    order[next[cells[i]]] = i
    next[cells[i]] += 1
  }
  return { first, order }
}

function moveBug(b, i, bugs, grid, x, y, seconds) {
  // Away from the neighbours that are too close, but no more than a few of them.
  let px = 0.0
  let py = 0.0
  const cx = Math.max(Math.min(Math.floor(b.x / CELL), COLUMNS - 3), 0)
  const cy = Math.max(Math.min(Math.floor(b.y / CELL), ROWS - 3), 0)
  for (let row = cy; row < cy + 3; row++) {
    const from = grid.first[row * COLUMNS + cx]
    const to = Math.min(grid.first[row * COLUMNS + cx + 3], from + 12)
    for (let k = from; k < to; k++) {
      const j = grid.order[k]
      if (j != i) {
        const dx = b.x - bugs[j].x
        const dy = b.y - bugs[j].y
        const d = dx * dx + dy * dy
        if (d < 64) {
          const push = (64 - d) / (d + 1)
          px += dx * push
          py += dy * push
        }
      }
    }
  }
  const [tx, ty] = [x - b.x, y - b.y]
  const far = Math.sqrt(tx * tx + ty * ty) + 0.001
  const speed = 26.0 + b.kind * 9
  const [vx, vy] = [b.vx * 0.9 + (tx / far * speed + clamp(px, -60, 60)) * 0.1, b.vy * 0.9 + (ty / far * speed + clamp(py, -60, 60)) * 0.1]
  return { x: b.x + vx * seconds, y: b.y + vy * seconds, vx, vy, health: b.health, hit: Math.max(b.hit - seconds, 0), kind: b.kind }
}

// The nearest bug around a point, or -1. It looks at a few rings of cells.
function nearest(world, grid, x, y, reach) {
  let best = -1
  let least = 1.0e12
  const [cx, cy] = [Math.floor(x / CELL + 1), Math.floor(y / CELL + 1)]
  for (let row = Math.max(cy - reach, 0); row <= Math.min(cy + reach, ROWS - 1); row++) {
    const left = Math.max(cx - reach, 0)
    const right = Math.min(cx + reach, COLUMNS - 1)
    for (let k = grid.first[row * COLUMNS + left]; k < grid.first[row * COLUMNS + right + 1]; k++) {
      const b = world.bugs[grid.order[k]]
      const [dx, dy] = [b.x - x, b.y - y]
      const d = dx * dx + dy * dy
      if (d < least && b.health > 0) { least = d; best = grid.order[k] }
    }
  }
  return best
}

function newBug(n) {
  const side = Math.floor(noise(n * 4) * 4)
  const along = noise(n * 4 + 1)
  const out = 10 + noise(n * 4 + 2) * 60
  const x = side == 0 ? -out : side == 1 ? W + out : along * W
  const y = side == 2 ? -out : side == 3 ? H + out : along * H
  const kind = Math.floor(noise(n * 4 + 3) * 3)
  return { x, y, vx: 0, vy: 0, health: 1.0 + kind, hit: 0, kind }
}

function moveShip(world, input, seconds) {
  let dx = (input.right ? 1.0 : 0.0) - (input.left ? 1.0 : 0.0)
  let dy = (input.down ? 1.0 : 0.0) - (input.up ? 1.0 : 0.0)
  if (input.touching) { dx = (input.x - world.x) / 30; dy = (input.y - world.y) / 30 }
  const long = Math.max(Math.hypot(dx, dy), 1)
  world.vx = lerp(world.vx, dx / long * 190, 0.2)
  world.vy = lerp(world.vy, dy / long * 190, 0.2)
  world.x = clamp(world.x + world.vx * seconds, 12, W - 12)
  world.y = clamp(world.y + world.vy * seconds, 12, H - 12)
  return world
}

function burst(world, x, y, count, color) {
  for (let i = 0; i < count && world.sparks.length < 6000; i++) {
    const n = world.killed * 16 + i + world.shots.length
    const turn = noise(n) * 6.283
    const speed = 30 + noise(n + 7919) * 130
    world.sparks.push({ x, y, vx: Math.cos(turn) * speed, vy: Math.sin(turn) * speed, left: 0.25 + noise(n + 104729) * 0.3, color })
  }
  return world
}

function colorOf(kind) { return kind == 0 ? 0x7bd88f : kind == 1 ? 0xf0c35e : 0xf2777a }

function update(world, input, seconds) {
  if (world.health <= 0) {
    world.over += seconds
    if (world.over > 0.7 && (input.tapped || input.fired)) return start()
    return world
  }
  world.time += seconds
  world = moveShip(world, input, seconds)

  // More and more bugs, up to a limit.
  const wanted = Math.min(MOST, 1e9)
  for (let i = 0; i < 100 && world.bugs.length < wanted; i++) {
    world.bugs.push(newBug(world.made))
    world.made++
  }

  const grid = sortIntoCells(world.bugs)
  const old = world.bugs
  const [x, y] = [world.x, world.y]
  let moved = []
  for (let i = 0; i < old.length; i++) moved.push(moveBug(old[i], i, old, grid, x, y, seconds))
  world.bugs = moved

  // More shots at once as time goes on.
  world.reload -= seconds
  if (world.reload <= 0) {
    world.reload = 0.09
    const at = nearest(world, grid, x, y, 14)
    const turn = at < 0 ? world.time * 3 : Math.atan2(old[at].y - y, old[at].x - x)
    const count = 3 + Math.min(Math.floor(world.time / 2), 57)
    for (let i = 0; i < count; i++) {
      const a = turn + (i - (count - 1) / 2) * Math.min(0.12, 6.283 / count)
      world.shots.push({ x, y, vx: Math.cos(a) * 420, vy: Math.sin(a) * 420, left: 1.2, power: 3 })
    }
  }
  for (const s of world.shots) { s.x += s.vx * seconds; s.y += s.vy * seconds; s.left -= seconds }
  for (let i = 0; i < world.shots.length; i++) {
    const s = { ...world.shots[i] }
    const c = cellOf(s.x, s.y)
    for (let k = grid.first[c]; k < grid.first[c + 1]; k++) {
      const j = grid.order[k]
      const b = { ...world.bugs[j] }
      if (b.health > 0 && Math.abs(b.x - s.x) < 7 && Math.abs(b.y - s.y) < 7) {
        world.bugs[j].health -= 1
        world.bugs[j].hit = 0.08
        world.bugs[j].vx += s.vx * 0.15
        world.bugs[j].vy += s.vy * 0.15
        world.shots[i].power -= 1
        if (s.power <= 1) world.shots[i].left = 0
        if (b.health <= 1) {
          world.killed++
          world = burst(world, b.x, b.y, 6, colorOf(b.kind))
        }
        break
      }
    }
  }
  world.shots = world.shots.filter(s => s.left > 0 && s.x > -20 && s.x < W + 20 && s.y > -20 && s.y < H + 20)
  world.bugs = world.bugs.filter(b => b.health > 0)
  for (const s of world.sparks) { s.x += s.vx * seconds; s.y += s.vy * seconds; s.left -= seconds }
  world.sparks = world.sparks.filter(s => s.left > 0)

  const close = world.bugs.reduce((n, b) => distance(b.x, b.y, x, y) < 13 ? n + 1 : n, 0)
  if (world.health <= 0) world = burst(world, x, y, 200, 0xffffff)
  return world
}


const clamp = (x, a, b) => Math.max(a, Math.min(x, b)), lerp = (a, b, t) => a + (b - a) * t;
const distance = (ax, ay, bx, by) => Math.sqrt((bx - ax) ** 2 + (by - ay) ** 2);
const M = (1n << 64n) - 1n;
// Few of these are needed in each step, so that BigInt is slow doesn't matter much.
function noise(n) {
  let z = BigInt(n) + 0x9e3779b97f4a7c15n & M;
  z = (z ^ z >> 30n) * 0xbf58476d1ce4e5b9n & M;
  z = (z ^ z >> 27n) * 0x94d049bb133111ebn & M;
  return Number((z ^ z >> 31n) >> 11n) / 2 ** 53;
}
let w = start();
w.time = 70;
w.health = 1000000;
const none = {};
for (let i = 0; i < 600; i++) w = update(w, none, 1 / 60);
const t = performance.now();
for (let i = 0; i < 600; i++) w = update(w, none, 1 / 60);
console.log(((performance.now() - t) / 600).toFixed(2) + " ms, " + w.bugs.length + " bugs, " + w.killed + " killed, health " + w.health);
