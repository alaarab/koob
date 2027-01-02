# Web pages

A page is two functions, and HTML is a value like any other:

```js
type App = { count: number }

function start(): App { return { count: 0 } }
function view(app: App): Html {
  return <main>
    <h1>{app.count} clicks</h1>
    <button onClick={() => app.count++}>One more</button>
    {app.count > 9 && <Praise count={app.count} />}
  </main>
}
function Praise(count: number): Html { return <p>{count} is a lot.</p> }

test("clicking", () => {
  let app = start()
  app = Page.click(app, "One more")
  expect(Page.text(view(app))).toBe("1 clicks One more")
})
```

- A handler changes the state, whichever component it is in. There are no hooks, no `setState` and no
  rules about when something runs. `e => app.text = e.value` gets the event.
- A component can take a function, as in `<List items={app.items} row={x => <li>{x.name}</li>} />` with
  `row: (x: Item) => Html`. What starts with `on` is a handler instead, for later.
- After each event, `view` says what the page should be, and only what differs changes in the
  browser. Components whose arguments stayed the same aren't called at all, without a `memo`.
- `key={x.id}` in a list keeps each element with its item when the order changes.
- The innermost element that listens for an event gets it, and nothing else does.
- Tests need no browser. `Page.click`, `Page.type` and `Page.press` find an element by its text, its
  label or its placeholder, and `Page.html` and `Page.text` show the page.
- `play` shows each save about 0.3 seconds later, with what you did on the page done again.
- All `.css` files in the folder are part of the page.

There is no routing, loading from a server, timer or storage for pages yet.
