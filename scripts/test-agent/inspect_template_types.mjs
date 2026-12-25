import fs from 'fs';

const content = fs.readFileSync('ui/src/lib/components/studio/designers/page/pageTemplateCatalog.js', 'utf8');
const idTitleType = [];
const blocks = content.split('{\n    "id":');
for (const b of blocks.slice(1)) {
  const id = b.match(/^\s*"([^"]+)"/)?.[1];
  const title = b.match(/"title":\s*"([^"]+)"/)?.[1];
  const pageType = b.match(/"pageType":\s*"([^"]+)"/)?.[1];
  if (id) idTitleType.push({ id, title, pageType });
}
console.log(JSON.stringify(idTitleType, null, 2));
