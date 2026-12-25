/**
 * Brace-depth extraction of navmenu group and item blocks.
 * Nested items stay inside their parent instead of stopping at the first closing brace.
 */

export function extractBlocks(body) {
  const blocks = [];
  let depth = 0;
  let blockStart = -1;
  let blockKind = "";
  let blockName = "";
  const text = String(body || "");

  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === "{") {
      if (depth === 0) {
        const prefix = text.slice(Math.max(0, i - 100), i).trim();
        const match = prefix.match(/(group|item)\s*(?:\(\s*([A-Za-z0-9_]+)\s*\)|\s+([A-Za-z0-9_]+))$/);
        if (match) {
          blockKind = match[1];
          blockName = match[2] || match[3] || "Section";
          blockStart = i + 1;
        }
      }
      depth += 1;
    } else if (ch === "}") {
      depth -= 1;
      if (depth === 0 && blockStart !== -1) {
        blocks.push({
          kind: blockKind,
          name: blockName,
          inner: text.slice(blockStart, i),
        });
        blockStart = -1;
        blockKind = "";
        blockName = "";
      }
    }
  }
  return blocks;
}

export function extractItems(body) {
  return extractBlocks(body).filter((block) => block.kind === "item");
}

/** Parent properties only. Nested group and item blocks are removed so a child caption cannot leak upward. */
export function ownText(body) {
  const text = String(body || "");
  const blocks = extractBlocks(text);
  if (!blocks.length) return text;
  let out = "";
  let cursor = 0;
  for (const block of blocks) {
    const open = text.indexOf(block.inner, cursor);
    if (open < 0) continue;
    const start = text.lastIndexOf("{", open);
    const end = open + block.inner.length + 1;
    out += text.slice(cursor, Math.max(cursor, start));
    cursor = Math.max(cursor, end);
  }
  out += text.slice(cursor);
  return out;
}
