export const examples: { name: string; source: string }[] = [
  {
    name: "Flowchart",
    source: `flowchart TD
  A([Mermaid text]) --> B{Supported?}
  B -- Yes --> C[Parse]
  B -- No --> H[Fall back]

  subgraph Pele
    C --> D[Layout]
    D --> E[Paint]
  end

  E --> F[(Canvas)]
  F -.-> G[Theme with props]
  click G "https://nsh.dev/modules/nsh-canvas/"`,
  },
  {
    name: "Sequence",
    source: `sequenceDiagram
  participant App
  participant Pele
  participant Canvas
  App->>Pele: Mermaid text
  Pele->>Pele: parse and lay out
  Pele-->>App: diagram
  App->>Canvas: draw(cx)
  Note over Canvas: replayed natively
  Canvas-->>App: pixels`,
  },
  {
    name: "Class",
    source: `classDiagram
  class Diagram {
    +number width
    +number height
    +draw(cx, theme, scale)
    +linkAt(x, y) LinkRegion
  }
  class Theme {
    +string bg
    +string fg
    +string[] series
  }
  class Mermaid
  Mermaid --> Diagram : renders
  Diagram ..> Theme : drawn with`,
  },
  {
    name: "State",
    source: `stateDiagram-v2
  [*] --> Idle
  Idle --> Rendering: source changes
  Rendering --> Drawn: ok
  Rendering --> Failed: PeleError
  Failed --> Rendering: source changes
  Drawn --> Rendering: source changes
  Drawn --> [*]`,
  },
  {
    name: "ER",
    source: `erDiagram
  CUSTOMER ||--o{ ORDER : places
  ORDER ||--|{ LINE_ITEM : contains
  PRODUCT ||--o{ LINE_ITEM : "ordered in"
  CUSTOMER {
    string name
    string email
  }
  ORDER {
    int id
    date created
  }`,
  },
  {
    name: "Gantt",
    source: `gantt
  title Release plan
  dateFormat YYYY-MM-DD
  section Engine
  Vendor pele        :done, a1, 2026-12-01, 5d
  Canvas painter     :active, a2, after a1, 8d
  section App
  Playground         :b1, after a2, 5d
  Ship               :crit, milestone, after b1, 0d`,
  },
  {
    name: "Pie",
    source: `pie title Where the time goes
  "Parse" : 18
  "Layout" : 47
  "Paint" : 35`,
  },
  {
    name: "Mindmap",
    source: `mindmap
  root((nsh-pele))
    Engine
      Parsers
      Layout
    Painter
      Shapes
      Text
      Links
    Theme
      Light
      Dark`,
  },
  {
    name: "Git",
    source: `gitGraph
  commit
  commit
  branch canvas
  checkout canvas
  commit
  commit
  checkout main
  merge canvas
  commit`,
  },
  {
    name: "XY chart",
    source: `xychart-beta
  title "Render time"
  x-axis [flow, seq, class, state, er, gantt]
  y-axis "ms" 0 --> 10
  bar [2, 3, 4, 2, 3, 5]
  line [2, 3, 4, 2, 3, 5]`,
  },
];
