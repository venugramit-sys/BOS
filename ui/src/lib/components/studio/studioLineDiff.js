/**
 * Line diff of installed source against the open tab.
 * Returns rows the studio dock can render. Equal files produce an empty change list.
 */

function splitLines(text) {
  return String(text || "").replace(/\r\n/g, "\n").split("\n");
}

export function lineDiff(installed, open) {
  const left = splitLines(installed);
  const right = splitLines(open);
  const rows = [];
  let i = 0;
  let j = 0;
  while (i < left.length && j < right.length) {
    if (left[i] === right[j]) {
      rows.push({ kind: "same", text: left[i] });
      i += 1;
      j += 1;
      continue;
    }
    const nextLeft = left.indexOf(right[j], i);
    const nextRight = right.indexOf(left[i], j);
    if (nextLeft === -1 && nextRight === -1) {
      rows.push({ kind: "removed", text: left[i] });
      rows.push({ kind: "added", text: right[j] });
      i += 1;
      j += 1;
    } else if (nextRight === -1 || (nextLeft !== -1 && nextLeft - i <= nextRight - j)) {
      rows.push({ kind: "removed", text: left[i] });
      i += 1;
    } else {
      rows.push({ kind: "added", text: right[j] });
      j += 1;
    }
  }
  while (i < left.length) {
    rows.push({ kind: "removed", text: left[i] });
    i += 1;
  }
  while (j < right.length) {
    rows.push({ kind: "added", text: right[j] });
    j += 1;
  }
  return rows;
}

export function diffSummary(rows) {
  const added = rows.filter((row) => row.kind === "added").length;
  const removed = rows.filter((row) => row.kind === "removed").length;
  if (!added && !removed) return "Open source matches the installed catalog object.";
  return `${removed} removed, ${added} added.`;
}
