// The same with Solid, which updates each place on its own through signals.
import { batch, createSelector, createSignal, For } from "solid-js"
import { render } from "solid-js/web"

const adjectives = ["pretty", "large", "big", "small", "tall", "short", "long", "handsome", "plain", "quaint", "clean", "elegant", "easy", "angry", "crazy", "helpful", "mushy", "odd", "unsightly", "adorable"]
const colors = ["red", "yellow", "blue", "green", "pink", "brown", "purple", "white", "black", "orange"]
const nouns = ["table", "chair", "house", "bbq", "desk", "car", "pony", "cookie", "sandwich", "burger", "pizza", "mouse", "keyboard"]

function make(state, count) {
  const rows = []
  for (let i = 0; i < count; i++) {
    const s = state.seed
    rows.push({ id: state.next++, label: `${adjectives[s % 20]} ${colors[Math.floor(s / 32) % 10]} ${nouns[Math.floor(s / 1024) % 13]}` })
    state.seed = (s * 48271) % 2147483647
  }
  return rows
}

function App() {
  const state = { next: 1, seed: 1 }
  const [rows, setRows] = createSignal([])
  const [selected, select] = createSignal(0)
  const isSelected = createSelector(selected)
  const make_ = n => make(state, n).map(r => { const [label, setLabel] = createSignal(r.label); return { id: r.id, label, setLabel } })
  return <main>
    <h1>Rows</h1>
    <button id="run" onClick={() => setRows(make_(1000))}>Create 1,000 rows</button>
    <button id="runlots" onClick={() => setRows(make_(10000))}>Create 10,000 rows</button>
    <button id="add" onClick={() => setRows([...rows(), ...make_(1000)])}>Append 1,000 rows</button>
    <button id="update" onClick={() => batch(() => { const all = rows(); for (let i = 0; i < all.length; i += 10) all[i].setLabel(l => l + " !!!") })}>Update every 10th row</button>
    <button id="clear" onClick={() => batch(() => { setRows([]); select(0) })}>Clear</button>
    <button id="swap" onClick={() => {
      const all = rows().slice()
      if (all.length > 998) {
        [all[1], all[998]] = [all[998], all[1]]
        setRows(all)
      }
    }}>Swap rows</button>
    <table><tbody>
      <For each={rows()}>{row => <tr class={isSelected(row.id) ? "danger" : ""}>
        <td class="id" textContent={row.id} />
        <td class="label"><a onClick={() => select(row.id)} textContent={row.label()} /></td>
        <td class="remove"><a aria-label="Remove" onClick={() => setRows(rows().filter(r => r.id !== row.id))}>×</a></td>
        <td class="rest" />
      </tr>}</For>
    </tbody></table>
  </main>
}

render(() => <App />, document.getElementById("page"))
