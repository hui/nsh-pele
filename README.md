# nsh-pele

[Pele](https://github.com/obsidianmd/pele) for [Native Shell](https://nsh.dev): Mermaid diagrams drawn on a native canvas.

Pele parses Mermaid text and lays it out. nsh-pele measures the labels with the platform's text engine and paints the result on an nsh [`Canvas`](https://nsh.dev/modules/nsh-canvas/), which replays it natively on each platform (Core Graphics on iOS, `android.graphics.Canvas` on Android). Parsing, layout and painting are a Rust port of pele 1.13.0, so no diagram code runs in JavaScript. It supports every diagram type pele does.

![The example app in light and dark](docs/screenshot.png)

## Install

```sh
nsh add nsh-pele
```

Commit `nsh.json` and `nsh.lock`, so that everyone builds with the same version. To use a checkout, run `nsh add --path ../nsh-pele` instead.

The package has Rust in it, so building an app that uses it needs the [Rust toolchain](https://rustup.rs) on development machines and in CI. The web target also needs `rustup target add wasm32-unknown-unknown`, `clang` and `llvm-ar`.

An app has every diagram type unless it names the ones it uses, which makes it smaller:

```sh
nsh add nsh-pele --features flowchart,sequence
```

| Diagram types | Web download of the example app, with brotli |
| --- | --- |
| `flowchart` | 1.7 MB |
| `flowchart`, `sequence`, `class`, `state`, `er`, `gantt` | 1.8 MB |
| every type | 2.2 MB |

nsh itself is 1.4 MB of each. nsh builds the web version for size. To have diagrams laid out about 1.5 times faster in the browser for 0.5 MB more, put this in `.cargo/config.toml` beside the app's `nsh.json`. The example app has it; the sizes above are without it.

```toml
[profile.web.package.nsh-pele-core]
opt-level = 3

[profile.web.package.nsh-pele]
opt-level = 3
```

The types are `agentflow`, `architecture`, `block`, `c4`, `class`, `cynefin`, `er`, `eventmodeling`, `flowchart`, `gantt`, `git`, `info`, `ishikawa`, `journey`, `kanban`, `mindmap`, `packet`, `pie`, `quadrant`, `radar`, `railroad`, `requirement`, `sankey`, `sequence`, `state`, `swimlane`, `timeline`, `treemap`, `treeview`, `usecase`, `venn`, `wardley`, `xychart`. `agentflow` and `swimlane` bring `flowchart` with them. For a type that is left out, `supports` returns `false` and `Mermaid` shows its `fallback`.

## Use

```tsx
import { mount, signal, View } from "nsh";
import { Mermaid } from "nsh-pele";

function App() {
  const source = signal(`flowchart LR
  A[Mermaid text] --> B[Canvas]`);
  return (
    <View style={{ flex: 1, padding: 16 }}>
      <Mermaid source={source()} />
    </View>
  );
}

mount(App);
```

`Mermaid` is a view: it takes every view prop (`style`, `class`, `testID`, ...) and these:

| Prop | Default | Description |
| --- | --- | --- |
| `source` | | Mermaid text. The diagram follows it when it changes. |
| `theme` | `"auto"` | `"auto"` follows the system's appearance, `"light"` and `"dark"` are fixed, or pass a `Theme`. |
| `options` | | Pele's render options: `fontFamily`, `fontFamilyMono`, `fontSize`, `padding`, `monospace`, `icons`, `config`, `links`, `maxEdges`, `now`, and the rest. |
| `fit` | `true` | Lays the diagram out for the width the view has, as pele's `mount()` does, and scales it down when it is still wider. `false` draws it at its natural size. |
| `zoom` | `false` | `true` lets the reader enlarge the diagram to 3 times its natural size. A number is another limit. Needs `fit`. |
| `onLink` | Opens the link | Called with the link that was pressed. |
| `onRender` | | Called with each diagram once it is laid out. |
| `onError` | | Called when the text cannot be rendered, with a `PeleError` for Mermaid errors. |
| `fallback` | The error's message | What shows in place of a diagram that cannot be rendered. |

The canvas is transparent. Put it on a view whose background is the theme's `bg`, because halos behind labels are painted in that color.

### Zoom

```tsx
<Mermaid zoom source={source()} style={{ flex: 1 }} />
```

The view becomes a native zooming scroll view that shows the diagram at the size that fits:

- A pinch, or the wheel with Ctrl held, zooms around the pointer.
- A double press zooms in on the point pressed, to the natural size or twice the size at rest. Another one goes back.
- Zoomed in, the diagram scrolls both ways, by touch, wheel or touchpad. Dragging with a mouse does not pan it: nsh leaves mouse drags to the app.

A new `source` or a new width starts at rest again. Give the view a height (`flex: 1`, `height`) to pan inside a fixed box; without one it is as tall as the diagram at rest. Do not put a zooming `Mermaid` in a scroll view that zooms as well.

## Theme

A `Theme` holds what pele's `--pele-*` CSS variables hold. Start from `lightTheme` or `darkTheme`:

```tsx
import { lightTheme, Mermaid, type Theme } from "nsh-pele";

const paper: Theme = {
  ...lightTheme,
  bg: "#fffcf0",
  fg: "#100f0f",
  muted: "#6f6e69",
  line: "#100f0f",
  surface: "#f2f0e5",
  surfaceAlt: "#e6e4d9",
  border: "#cecdc3",
  accent: "#205ea6",
};

<Mermaid source={source()} theme={paper} />;
```

`series` holds the eight chart and category colors, `radius` the corner radius, and `titleWeight`, `headingWeight` and `boldWeight` the font weights. A theme change redraws the canvas without laying the diagram out again. Colors that a diagram sets itself (`style`, `classDef`, Mermaid's palette theme variables) win over the theme, as in pele.

Fonts are render options, not theme values, because labels are measured in them: pass `options={{ fontFamily: "Inter" }}`. The defaults are `system-ui` and `monospace`. Call `forgetTextWidths()` after registering a font that diagrams already used; it also drops the diagrams kept from before.

## Without the component

`renderDiagram` returns a diagram that draws on any 2D context, such as an `OffscreenCanvas` to export a PNG:

```ts
import { OffscreenCanvas } from "nsh";
import { darkTheme, renderDiagram } from "nsh-pele";

const diagram = renderDiagram(source, { fontSize: 14 });
const canvas = new OffscreenCanvas(diagram.width, diagram.height);
diagram.draw(canvas.getContext("2d")!, darkTheme);
const png = await canvas.convertToBlob({ scale: 2 });
```

A diagram has `type`, `width`, `height`, `title`, `links`, `draw(cx, theme?, scale?)` and `linkAt(x, y, scale?)`. `renderDiagram` keeps the last 32 diagrams, so rendering one again with the same text and options returns it at once, also in `Mermaid`. It does not keep Gantt charts, which depend on the current time, or diagrams with an `icons` resolver, which may have more icons later. `renderDiagram` is synchronous and throws a `PeleError` (`code`, `line`, `column`, `snippet`) for text pele cannot render. `detectType` and `supports` are pele's.

## How it works

`crates/pele` is pele in Rust, published as [`nsh-pele-core`](https://crates.io/crates/nsh-pele-core): a crate of its own that knows nothing of nsh and turns Mermaid text into the same SVG string pele writes. `src/` is the nshm around it.

1. `src/lib.rs` runs the crate with a text measurer backed by a canvas's `measureText`, so nodes are sized for the fonts the platform draws.
2. `src/svg.rs` reads the SVG back, one element at a time. Pele writes a narrow vocabulary: groups, paths, rectangles, circles, ellipses, polygons, text and links, with colors as `var(--pele-*)` references.
3. `src/paint.rs` resolves those references against the theme and turns the elements into one list of canvas operations, which sets a property of the canvas only where it changes. A theme change repeats only this step.
4. `src/paint.ts` replays the list on the canvas.

`crates/pele-text`, published as `nsh-pele-text`, has the macros the port writes its output with: `text!` and `put!` take what `format!` and `write!` take, and append each part directly.

### The port and the original

The crate gives the same SVG as pele 1.13.0, character for character, and the same error messages and positions. `crates/pele/tests/original.json` holds diagrams of every type with pele's own output. Two differences are known:

- Where JavaScript would cut an emoji in half, the port keeps or drops the whole character. A state diagram's `note left of A:😀 text`, with no space before the colon, comes out a few points narrower.
- A link to a host that is not valid Punycode, such as `https://xn--/`, is refused.

Compared with running pele's own JavaScript in nsh, on the example app's ten diagrams, from the fastest to the slowest one, once warm:

| | pele.js | Rust port |
| --- | --- | --- |
| Layout in a native app | 0.38 to 2.6 ms | 0.014 to 0.08 ms |
| Layout and first drawing in a native app | 0.68 to 3.6 ms | 0.07 to 0.29 ms |
| Layout in a browser | 0.03 to 0.37 ms | 0.04 to 0.29 ms |
| Layout in a browser, built for speed | | 0.03 to 0.18 ms |
| Web download, runtime and app, with brotli | 1.6 MB | 2.2 MB |

The native times are of release packages on Linux. The first diagram an app shows takes longer: a few milliseconds in a native app, about 35 ms in a browser.

## Limits

- Math (`$$...$$`) and other HTML labels are not drawn: a canvas has no HTML.
- A group's opacity is applied to each shape in it, so overlapping shapes in a translucent group show through each other.
- Icons from an `icons` resolver may use paths, lines, polylines, polygons, rectangles, circles and ellipses.
- Images in diagrams are drawn into the box the diagram gives them, without preserving their aspect ratio.

## Develop

The example app in `example/` is a playground with ten diagram types and a light and dark switch.

```sh
cd example
nsh run                 # this machine's native window
nsh run --target web    # in a browser
nsh test                # headless tests
nsh check               # types, including ../src
```

The port's own tests run without nsh, in a few seconds:

```sh
cd crates/pele
cargo test
```

## License

`nsh-pele` uses the MIT license. The `nsh-pele-core` package includes the MIT notice for Pele, copyright kepano, and the ISC notice for the Lucide icon.
