// The same as koob/main.koob, the way that the React docs recommend.
import { memo, useReducer } from "react"
import { createRoot } from "react-dom/client"

const adjectives = ["pretty", "large", "big", "small", "tall", "short", "long", "handsome", "plain", "quaint", "clean", "elegant", "easy", "angry", "crazy", "helpful", "mushy", "odd", "unsightly", "adorable"]
const colors = ["red", "yellow", "blue", "green", "pink", "brown", "purple", "white", "black", "orange"]
const nouns = ["table", "chair", "house", "bbq", "desk", "car", "pony", "cookie", "sandwich", "burger", "pizza", "mouse", "keyboard"]

function append(app, count) {
  const rows = app.rows.slice()
  let { next, seed: s } = app
  for (let i = 0; i < count; i++) {
    rows.push({ id: next, label: `${adjectives[s % 20]} ${colors[Math.floor(s / 32) % 10]} ${nouns[Math.floor(s / 1024) % 13]}` })
    next++
    s = (s * 48271) % 2147483647
  }
  return { ...app, rows, next, seed: s }
}

function reduce(app, action) {
  switch (action.type) {
    case "run": return append({ ...app, rows: [] }, 1000)
    case "runlots": return append({ ...app, rows: [] }, 10000)
    case "add": return append(app, 1000)
    case "update": {
      const rows = app.rows.slice()
      for (let i = 0; i < rows.length; i += 10) rows[i] = { ...rows[i], label: rows[i].label + " !!!" }
      return { ...app, rows }
    }
    case "clear": return { ...app, rows: [], selected: 0 }
    case "swap": {
      if (app.rows.length <= 998) return app
      const rows = app.rows.slice()
      ;[rows[1], rows[998]] = [rows[998], rows[1]]
      return { ...app, rows }
    }
    case "select": return { ...app, selected: action.id }
    case "remove": return { ...app, rows: app.rows.filter(r => r.id !== action.id) }
  }
}

const RowView = memo(function RowView({ row, selected, send }) {
  return <tr className={selected ? "danger" : ""}>
    <td className="id">{row.id}</td>
    <td className="label"><a onClick={() => send({ type: "select", id: row.id })}>{row.label}</a></td>
    <td className="remove"><a aria-label="Remove" onClick={() => send({ type: "remove", id: row.id })}>×</a></td>
    <td className="rest"></td>
  </tr>
})

function App() {
  const [app, send] = useReducer(reduce, { rows: [], next: 1, seed: 1, selected: 0 })
  return <main>
    <h1>Rows</h1>
    <button id="run" onClick={() => send({ type: "run" })}>Create 1,000 rows</button>
    <button id="runlots" onClick={() => send({ type: "runlots" })}>Create 10,000 rows</button>
    <button id="add" onClick={() => send({ type: "add" })}>Append 1,000 rows</button>
    <button id="update" onClick={() => send({ type: "update" })}>Update every 10th row</button>
    <button id="clear" onClick={() => send({ type: "clear" })}>Clear</button>
    <button id="swap" onClick={() => send({ type: "swap" })}>Swap rows</button>
    <table><tbody>
      {app.rows.map(row => <RowView key={row.id} row={row} selected={row.id === app.selected} send={send} />)}
    </tbody></table>
  </main>
}

createRoot(document.getElementById("page")).render(<App />)
