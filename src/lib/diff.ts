// Turns the text of `git diff` into rows that can be shown as a unified or side-by-side view.

export type URow = {
  kind: "hunk" | "ctx" | "add" | "del" | "meta";
  oldNo?: number;
  newNo?: number;
  text: string;
};

export type Side = { no: number; text: string; t: "ctx" | "del" | "add" };
export type SRow =
  | { kind: "hunk" | "meta"; text: string }
  | { kind: "line"; l?: Side; r?: Side };

export const MAX_ROWS = 4000; // keeps huge diffs from using lots of memory

export function parseUnified(diff: string): URow[] {
  const rows: URow[] = [];
  let o = 0;
  let n = 0;
  let inHunk = false;
  for (const line of diff.replace(/\n$/, "").split("\n")) {
    if (rows.length >= MAX_ROWS) break;
    if (line.startsWith("@@")) {
      const m = /@@ -(\d+)(?:,\d+)? \+(\d+)/.exec(line);
      o = m ? Number(m[1]) : 0;
      n = m ? Number(m[2]) : 0;
      inHunk = true;
      rows.push({ kind: "hunk", text: line });
      continue;
    }
    if (!inHunk) {
      if (line.startsWith("Binary files") || line.startsWith("(")) rows.push({ kind: "meta", text: line });
      continue; // skip the "diff --git", "index", "---" and "+++" header lines
    }
    if (line.startsWith("+")) rows.push({ kind: "add", newNo: n++, text: line.slice(1) });
    else if (line.startsWith("-")) rows.push({ kind: "del", oldNo: o++, text: line.slice(1) });
    else if (line.startsWith("\\")) rows.push({ kind: "meta", text: line });
    else rows.push({ kind: "ctx", oldNo: o++, newNo: n++, text: line.slice(1) });
  }
  return rows;
}

/** Side by side: a block of removed lines is shown next to the block of added lines that replaces it. */
export function toSplit(rows: URow[]): SRow[] {
  const out: SRow[] = [];
  let i = 0;
  while (i < rows.length) {
    const r = rows[i];
    if (r.kind === "hunk" || r.kind === "meta") {
      out.push({ kind: r.kind, text: r.text });
      i++;
      continue;
    }
    if (r.kind === "ctx") {
      out.push({
        kind: "line",
        l: { no: r.oldNo ?? 0, text: r.text, t: "ctx" },
        r: { no: r.newNo ?? 0, text: r.text, t: "ctx" },
      });
      i++;
      continue;
    }
    const dels: URow[] = [];
    const adds: URow[] = [];
    while (i < rows.length && rows[i].kind === "del") dels.push(rows[i++]);
    while (i < rows.length && rows[i].kind === "add") adds.push(rows[i++]);
    const count = Math.max(dels.length, adds.length);
    for (let k = 0; k < count; k++) {
      const d = dels[k];
      const a = adds[k];
      out.push({
        kind: "line",
        l: d ? { no: d.oldNo ?? 0, text: d.text, t: "del" } : undefined,
        r: a ? { no: a.newNo ?? 0, text: a.text, t: "add" } : undefined,
      });
    }
  }
  return out;
}
