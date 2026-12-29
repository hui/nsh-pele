import { Path2D, type CanvasRenderingContext2D } from "nsh";

/** What `src/paint.rs` makes of a diagram: operations as numbers, some of which index `strings`. */
export interface Painting {
  numbers: Float64Array;
  /** The data of a path makes way for the path once that is parsed. */
  strings: (string | Path2D)[];
}

/** Reads the form a painting crosses from Rust in. */
export function readPainting({ numbers, strings }: { numbers: Uint8Array; strings: string }): Painting {
  // The bytes start wherever the platform put them, and floats have to start at a multiple of 8.
  const bytes = numbers.byteOffset % 8 === 0 ? numbers : numbers.slice();
  return { numbers: new Float64Array(bytes.buffer, bytes.byteOffset, bytes.byteLength / 8), strings: strings.split("\0") };
}

// The codes in `op` of `src/paint.rs`, and those that set a property, in the order of `Property` there.
const TRANSFORM = 0;
const RESTORE = 1;
const FILL = 2;
const STROKE = 3;
const FILL_TEXT = 4;
const STROKE_TEXT = 5;
const IMAGE = 6;
const DASH = 7;
const ALPHA = 8;
const FILL_STYLE = 9;
const STROKE_STYLE = 10;
const LINE_WIDTH = 11;
const LINE_CAP = 12;
const LINE_JOIN = 13;
const DASH_OFFSET = 14;
const FONT = 15;
const TEXT_ALIGN = 16;

const CAPS = ["butt", "round", "square"] as const;
const JOINS = ["miter", "round", "bevel"] as const;
const ALIGNS = ["left", "center", "right"] as const;

function pathAt(strings: Painting["strings"], place: number): Path2D {
  const part = strings[place];
  return typeof part === "string" ? (strings[place] = new Path2D(part)) : part;
}

/** Draws a painting at `scale`. */
export function replay(cx: CanvasRenderingContext2D, { numbers, strings }: Painting, scale: number): void {
  cx.save();
  cx.scale(scale, scale);
  cx.textBaseline = "alphabetic";
  const end = numbers.length;
  let at = 0;
  while (at < end) {
    const code = numbers[at];
    // The first operand; each case steps past those it has.
    const value = numbers[at + 1];
    switch (code) {
      case FILL:
        cx.fill(pathAt(strings, value));
        at += 2;
        break;
      case STROKE:
        cx.stroke(pathAt(strings, value));
        at += 2;
        break;
      case FILL_TEXT:
        cx.fillText(strings[value] as string, numbers[at + 2], numbers[at + 3]);
        at += 4;
        break;
      case STROKE_TEXT:
        cx.strokeText(strings[value] as string, numbers[at + 2], numbers[at + 3]);
        at += 4;
        break;
      case TRANSFORM:
        cx.save();
        cx.transform(value, numbers[at + 2], numbers[at + 3], numbers[at + 4], numbers[at + 5], numbers[at + 6]);
        at += 7;
        break;
      case RESTORE:
        cx.restore();
        at += 1;
        break;
      case ALPHA:
        cx.globalAlpha = value;
        at += 2;
        break;
      case FILL_STYLE:
        cx.fillStyle = strings[value] as string;
        at += 2;
        break;
      case STROKE_STYLE:
        cx.strokeStyle = strings[value] as string;
        at += 2;
        break;
      case LINE_WIDTH:
        cx.lineWidth = value;
        at += 2;
        break;
      case LINE_CAP:
        cx.lineCap = CAPS[value];
        at += 2;
        break;
      case LINE_JOIN:
        cx.lineJoin = JOINS[value];
        at += 2;
        break;
      case DASH_OFFSET:
        cx.lineDashOffset = value;
        at += 2;
        break;
      case FONT:
        cx.font = strings[value] as string;
        at += 2;
        break;
      case TEXT_ALIGN:
        cx.textAlign = ALIGNS[value];
        at += 2;
        break;
      case DASH:
        cx.setLineDash(Array.from(numbers.subarray(at + 2, at + 2 + value)));
        at += 2 + value;
        break;
      case IMAGE:
        cx.drawImage(strings[value] as string, numbers[at + 2], numbers[at + 3], numbers[at + 4], numbers[at + 5]);
        at += 6;
        break;
      default:
        throw new Error(`nsh-pele: unknown paint operation ${code}`);
    }
  }
  cx.restore();
}
