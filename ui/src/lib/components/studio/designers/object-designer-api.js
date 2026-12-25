/**
 * Compiler-backed parse and span edits for query, view, permission set, and state machine.
 * Opening only parses. Source changes only when an edit operation is applied.
 */

async function call(url, body) {
  const res = await fetch(url, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = { error: text };
  }
  if (!res.ok) {
    const err = new Error(data?.message || data?.error || `Request failed (${res.status})`);
    err.status = res.status;
    throw err;
  }
  return data;
}

export const objectDesignerApi = {
  parse: (source, packageName) =>
    call("/api/v1/objects/parse", { source, package_name: packageName || "bos.app" }),
  edit: (source, op, packageName) =>
    call("/api/v1/objects/edit", { source, op, package_name: packageName || "bos.app" }),
  lsp: (source, action, line, column, newName) =>
    call("/api/v1/objects/lsp", { source, action, line, column, new_name: newName }),
};
