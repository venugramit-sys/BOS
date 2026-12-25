/**
 * Catalog objects whose stored definition or source mentions the open object name.
 * The open object itself is excluded.
 */

function objectName(obj) {
  return obj?.name || obj?.object_name || "";
}

export function whereUsed(catalog, name) {
  const needle = String(name || "").trim();
  if (!needle) return [];
  const hits = [];
  for (const obj of catalog || []) {
    const current = objectName(obj);
    if (!current || current === needle) continue;
    const haystack = JSON.stringify({
      name: current,
      target: obj.target_table || obj.target_page || obj.definition?.target_table || "",
      source: obj.source_script || obj.definition?.source_script || "",
      definition: obj.definition || {},
    });
    if (haystack.includes(needle)) {
      hits.push({
        name: current,
        object_type: obj.object_type || "",
        package_name: obj.package_name || "",
      });
    }
  }
  return hits.slice(0, 40);
}
