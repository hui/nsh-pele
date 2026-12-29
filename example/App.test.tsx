import { expect, open, test } from "nsh/test";

test("draws the picked example and reports a diagram it cannot parse", async () => {
  const app = await open("./App.tsx");
  expect(app.shows("label:flowchart diagram")).toBe(true);

  await app.press("Sequence");
  expect(app.shows("label:sequence diagram")).toBe(true);
  expect(app.value("id:source")).toContain("sequenceDiagram");

  await app.clear("id:source");
  await app.type("id:source", "flowchart LR\n  A -->");
  expect(app.count("role:image")).toBe(0);
  expect(app.texts("id:diagram").join("\n")).toContain("Parse error on line 2");

  await app.clear("id:source");
  await app.type("id:source", "pie\n  \"a\" : 1\n  \"b\" : 2");
  expect(app.shows("label:pie diagram")).toBe(true);
});

test("fits a wide diagram to the width it has", async () => {
  const app = await open("./App.tsx", { width: 390, height: 844 });
  await app.press("Gantt");
  const canvas = app.layout("label:gantt diagram");
  expect(canvas!.width).toBeLessThanOrEqual(390 - 32);
  expect(canvas!.width).toBeGreaterThan(200);
});

test("opens a link pressed in a diagram that zooms, and nothing beside it", async () => {
  const app = await open("./App.tsx", { width: 760, height: 1400 });
  const canvas = app.layout("label:flowchart diagram")!;
  // The linked node is the last one, left of the middle.
  const y = canvas.height - 24;
  await app.press("label:flowchart diagram", { position: { x: canvas.width * 0.9, y } });
  expect(app.texts("id:pressed").join("")).toBe("");
  await app.press("label:flowchart diagram", { position: { x: canvas.width * 0.3, y } });
  expect(app.texts("id:pressed").join("")).toBe("https://nsh.dev/modules/nsh-canvas/");
});
