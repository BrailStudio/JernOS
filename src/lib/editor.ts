// CodeMirror 6 setup. Chosen over Monaco (the engine inside VS Code) because it uses a fraction
// of the memory: one editor view, language support loaded only when a file of that type is opened.
import { EditorState, StateEffect, StateField, Prec, type Extension, type Text } from "@codemirror/state";
import {
  EditorView, keymap, lineNumbers, highlightActiveLine, highlightActiveLineGutter,
  drawSelection, highlightSpecialChars, Decoration, WidgetType, ViewPlugin,
  type DecorationSet, type ViewUpdate,
} from "@codemirror/view";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { searchKeymap, highlightSelectionMatches } from "@codemirror/search";
import {
  bracketMatching, indentOnInput, syntaxHighlighting, foldGutter, foldKeymap, HighlightStyle,
} from "@codemirror/language";
import { closeBrackets, closeBracketsKeymap } from "@codemirror/autocomplete";
import { tags as t } from "@lezer/highlight";

const theme = EditorView.theme(
  {
    "&": { color: "var(--text)", backgroundColor: "var(--ink)", height: "100%", fontSize: "13px" },
    ".cm-content": { fontFamily: "var(--mono)", caretColor: "var(--signal)" },
    ".cm-cursor": { borderLeftColor: "var(--signal)" },
    "&.cm-focused": { outline: "none" },
    ".cm-gutters": { backgroundColor: "var(--ink)", color: "var(--dim)", border: "none" },
    ".cm-activeLine": { backgroundColor: "rgba(143, 180, 255, 0.06)" },
    ".cm-activeLineGutter": { backgroundColor: "rgba(143, 180, 255, 0.08)", color: "var(--text)" },
    ".cm-selectionBackground, &.cm-focused .cm-selectionBackground, ::selection": {
      backgroundColor: "rgba(255, 181, 71, 0.25)",
    },
    ".cm-matchingBracket": { backgroundColor: "rgba(95, 224, 168, 0.25)", outline: "none" },
    ".cm-panels": { backgroundColor: "var(--panel)", color: "var(--text)" },
    ".cm-searchMatch": { backgroundColor: "rgba(255, 181, 71, 0.3)" },
    ".cm-scroller": { overflow: "auto" },
    ".cm-ghost": { color: "var(--dim)", opacity: "0.75", fontStyle: "italic", whiteSpace: "pre-wrap" },
    ".cm-conflict-ours": { backgroundColor: "rgba(95, 224, 168, 0.10)" },
    ".cm-conflict-theirs": { backgroundColor: "rgba(143, 180, 255, 0.10)" },
    ".cm-conflict-marker": { backgroundColor: "rgba(255, 181, 71, 0.14)", color: "var(--dim)" },
    ".cm-conflict-bar": { display: "flex", flexWrap: "wrap", gap: "6px", padding: "4px 8px", backgroundColor: "var(--raise)", borderBottom: "1px solid var(--line)" },
    ".cm-conflict-bar button": { background: "transparent", border: "1px solid var(--line)", borderRadius: "5px", color: "var(--text)", fontSize: "12px", padding: "1px 8px", cursor: "pointer" },
    ".cm-conflict-bar button:hover": { borderColor: "var(--signal)" },
  },
  { dark: true },
);

const highlight = HighlightStyle.define([
  { tag: [t.keyword, t.controlKeyword, t.operatorKeyword, t.modifier], color: "#ffb547" },
  { tag: [t.string, t.special(t.string), t.regexp], color: "#5fe0a8" },
  { tag: [t.number, t.bool, t.null, t.atom], color: "#ff8f9c" },
  { tag: [t.comment, t.lineComment, t.blockComment], color: "#7084a8", fontStyle: "italic" },
  { tag: [t.function(t.variableName), t.function(t.propertyName), t.definition(t.function(t.variableName))], color: "#8fb4ff" },
  { tag: [t.typeName, t.className, t.namespace], color: "#c4a7ff" },
  { tag: [t.propertyName, t.attributeName], color: "#a9c7ff" },
  { tag: [t.tagName, t.heading], color: "#ffb547" },
  { tag: [t.meta, t.punctuation, t.operator], color: "#9fb2d4" },
  { tag: t.link, color: "#8fb4ff", textDecoration: "underline" },
]);


// ------------------------------------------------------------------ inline AI suggestions
// Grey "ghost" text after the cursor. Tab accepts, Esc dismisses. It only asks the model when
// you pause typing at the end of a line, at most every 2 seconds, and only if it is switched on.

export type AiHook = {
  enabled: () => boolean;
  fetch: (ctx: { path: string; before: string; after: string }) => Promise<string>;
};

type Ghost = { pos: number; text: string } | null;
const setGhost = StateEffect.define<Ghost>();

class GhostWidget extends WidgetType {
  constructor(readonly text: string) {
    super();
  }
  eq(o: GhostWidget) {
    return o.text === this.text;
  }
  toDOM() {
    const s = document.createElement("span");
    s.className = "cm-ghost";
    s.textContent = this.text;
    return s;
  }
}

const ghostField = StateField.define<Ghost>({
  create: () => null,
  update(v, tr) {
    for (const e of tr.effects) if (e.is(setGhost)) return e.value;
    if (tr.docChanged || tr.selection) return null; // any typing or cursor move hides it
    return v;
  },
  provide: (f) =>
    EditorView.decorations.from(f, (v) =>
      v ? Decoration.set([Decoration.widget({ widget: new GhostWidget(v.text), side: 1 }).range(v.pos)]) : Decoration.none,
    ),
});

/** Clean up what the model returned: no code fences, at most 3 short lines, no repeated text. */
function tidy(raw: string, currentLine: string): string {
  let t = raw.replace(/^```[a-zA-Z0-9_+-]*\n?/, "").replace(/\n?```\s*$/, "");
  t = t.replace(/\s+$/, "");
  if (currentLine.trim() && t.startsWith(currentLine)) t = t.slice(currentLine.length);
  t = t.split("\n").slice(0, 3).join("\n");
  if (t.length > 400) t = t.slice(0, 400);
  return t.trim() ? t : "";
}

function inlineAi(hook: AiHook, path: string): Extension {
  const trigger = ViewPlugin.fromClass(
    class {
      timer: number | undefined;
      seq = 0;
      last = 0;
      constructor(readonly view: EditorView) {}

      update(u: ViewUpdate) {
        if (!u.docChanged && !u.selectionSet) return;
        window.clearTimeout(this.timer);
        this.seq++; // any pending answer is now out of date
        if (!u.docChanged) return; // only typing triggers a suggestion
        if (u.transactions.some((t) => t.isUserEvent("input.complete"))) return; // just accepted one
        if (!hook.enabled()) return;
        this.timer = window.setTimeout(() => this.ask(), 900);
      }

      async ask() {
        const view = this.view;
        const state = view.state;
        const sel = state.selection.main;
        if (!sel.empty || !hook.enabled()) return;
        const line = state.doc.lineAt(sel.head);
        if (sel.head !== line.to) return; // only at the end of a line
        const before = state.sliceDoc(Math.max(0, sel.head - 1500), sel.head);
        if (before.trim().length < 3) return;
        const now = Date.now();
        if (now - this.last < 2000) return;
        this.last = now;
        const after = state.sliceDoc(sel.head, Math.min(state.doc.length, sel.head + 500));
        const my = ++this.seq;
        let text = "";
        try {
          text = await hook.fetch({ path, before, after });
        } catch {
          return;
        }
        if (my !== this.seq || view.state.doc !== state.doc) return; // you kept typing
        text = tidy(text, line.text);
        if (text) view.dispatch({ effects: setGhost.of({ pos: sel.head, text }) });
      }

      destroy() {
        window.clearTimeout(this.timer);
      }
    },
  );

  const keys = Prec.highest(
    keymap.of([
      {
        key: "Tab",
        run: (view) => {
          const g = view.state.field(ghostField);
          if (!g) return false; // no suggestion: Tab indents as usual
          view.dispatch({
            changes: { from: g.pos, insert: g.text },
            selection: { anchor: g.pos + g.text.length },
            effects: setGhost.of(null),
            userEvent: "input.complete",
          });
          return true;
        },
      },
      {
        key: "Escape",
        run: (view) => {
          if (!view.state.field(ghostField)) return false;
          view.dispatch({ effects: setGhost.of(null) });
          return true;
        },
      },
    ]),
  );

  return [ghostField, keys, trigger];
}

// ------------------------------------------------------------------ merge conflicts
// Finds <<<<<<< ======= >>>>>>> blocks, colors the two sides, and adds a bar above each block:
// Accept current | Accept incoming | Accept both | Ask the assistant.

type Conflict = {
  start: number; // line numbers, 1-based
  mid: number;
  end: number;
  ours: string;
  theirs: string;
  ourLabel: string;
  theirLabel: string;
  lines: [number, number, number, number]; // ours first, ours last, theirs first, theirs last
};

function findConflicts(doc: Text): Conflict[] {
  const out: Conflict[] = [];
  if (doc.length > 500_000) return out; // keep big files fast
  let start = 0;
  let base = 0;
  let mid = 0;
  for (let n = 1; n <= doc.lines; n++) {
    const t = doc.line(n).text;
    if (t.startsWith("<<<<<<<")) {
      start = n;
      base = 0;
      mid = 0;
    } else if (start && !mid && t.startsWith("|||||||")) {
      base = n;
    } else if (start && !mid && t === "=======") {
      mid = n;
    } else if (start && mid && t.startsWith(">>>>>>>")) {
      const oEnd = (base || mid) - 1;
      const slice = (a: number, b: number) => (a <= b ? doc.sliceString(doc.line(a).from, doc.line(b).to) : "");
      out.push({
        start,
        mid,
        end: n,
        ours: slice(start + 1, oEnd),
        theirs: slice(mid + 1, n - 1),
        ourLabel: doc.line(start).text.slice(7).trim() || "current",
        theirLabel: t.slice(7).trim() || "incoming",
        lines: [start + 1, oEnd, mid + 1, n - 1],
      });
      start = 0;
      mid = 0;
      base = 0;
    }
  }
  return out;
}

function resolveConflict(view: EditorView, idx: number, how: "ours" | "theirs" | "both") {
  const doc = view.state.doc;
  const c = findConflicts(doc)[idx];
  if (!c) return;
  const text = how === "ours" ? c.ours : how === "theirs" ? c.theirs : [c.ours, c.theirs].filter(Boolean).join("\n");
  const from = doc.line(c.start).from;
  let to = doc.line(c.end).to;
  if (text === "" && to < doc.length) to += 1; // remove the empty line too
  view.dispatch({ changes: { from, to, insert: text } });
}

class ConflictBar extends WidgetType {
  constructor(
    readonly idx: number,
    readonly c: Conflict,
    readonly onAsk?: (idx: number) => void,
  ) {
    super();
  }
  eq(o: ConflictBar) {
    return o.idx === this.idx && o.c.ourLabel === this.c.ourLabel && o.c.theirLabel === this.c.theirLabel;
  }
  toDOM(view: EditorView) {
    const bar = document.createElement("div");
    bar.className = "cm-conflict-bar";
    const add = (label: string, run: () => void) => {
      const b = document.createElement("button");
      b.textContent = label;
      b.onmousedown = (e) => {
        e.preventDefault();
        run();
      };
      bar.appendChild(b);
    };
    add(`Accept current (${this.c.ourLabel})`, () => resolveConflict(view, this.idx, "ours"));
    add(`Accept incoming (${this.c.theirLabel})`, () => resolveConflict(view, this.idx, "theirs"));
    add("Accept both", () => resolveConflict(view, this.idx, "both"));
    if (this.onAsk) add("Ask the assistant", () => this.onAsk?.(this.idx));
    return bar;
  }
}

function conflictExtension(onAsk?: (idx: number) => void): Extension {
  const build = (doc: Text): DecorationSet => {
    const ranges = [];
    findConflicts(doc).forEach((c, i) => {
      ranges.push(Decoration.widget({ widget: new ConflictBar(i, c, onAsk), block: true, side: -1 }).range(doc.line(c.start).from));
      for (let n = c.start; n <= c.end; n++) {
        const cls =
          n === c.start || n === c.mid || n === c.end || doc.line(n).text.startsWith("|||||||")
            ? "cm-conflict-marker"
            : n < c.mid
              ? "cm-conflict-ours"
              : "cm-conflict-theirs";
        ranges.push(Decoration.line({ class: cls }).range(doc.line(n).from));
      }
    });
    return Decoration.set(ranges, true);
  };
  return StateField.define<DecorationSet>({
    create: (state) => build(state.doc),
    update: (v, tr) => (tr.docChanged ? build(tr.state.doc) : v),
    provide: (f) => EditorView.decorations.from(f),
  });
}

export async function languageFor(path: string): Promise<Extension | null> {
  const ext = path.split(".").pop()?.toLowerCase() ?? "";
  switch (ext) {
    case "js": case "jsx": case "mjs": case "cjs":
      return (await import("@codemirror/lang-javascript")).javascript({ jsx: true });
    case "ts": case "tsx": case "mts":
      return (await import("@codemirror/lang-javascript")).javascript({ jsx: true, typescript: true });
    case "json":
      return (await import("@codemirror/lang-json")).json();
    case "py":
      return (await import("@codemirror/lang-python")).python();
    case "rs":
      return (await import("@codemirror/lang-rust")).rust();
    case "html": case "htm": case "svelte": case "vue":
      return (await import("@codemirror/lang-html")).html();
    case "css":
      return (await import("@codemirror/lang-css")).css();
    case "md": case "markdown":
      return (await import("@codemirror/lang-markdown")).markdown();
    default:
      return null;
  }
}

export async function makeState(
  doc: string,
  path: string,
  onDirty: () => void,
  onSave: () => void,
  opts: { ai?: AiHook; onAskConflict?: (idx: number) => void } = {},
): Promise<EditorState> {
  const lang = await languageFor(path);
  return EditorState.create({
    doc,
    extensions: [
      lineNumbers(),
      highlightActiveLineGutter(),
      highlightSpecialChars(),
      history(),
      foldGutter(),
      drawSelection(),
      indentOnInput(),
      bracketMatching(),
      closeBrackets(),
      highlightActiveLine(),
      highlightSelectionMatches(),
      syntaxHighlighting(highlight),
      theme,
      keymap.of([
        { key: "Mod-s", run: () => { onSave(); return true; } },
        ...closeBracketsKeymap,
        ...defaultKeymap,
        ...searchKeymap,
        ...historyKeymap,
        ...foldKeymap,
        indentWithTab,
      ]),
      EditorView.updateListener.of((u) => { if (u.docChanged) onDirty(); }),
      lang ?? [],
      conflictExtension(opts.onAskConflict),
      ...(opts.ai ? [inlineAi(opts.ai, path)] : []),
    ],
  });
}
