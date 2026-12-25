import pg from '../../ui/node_modules/pg/lib/index.js';
const { Client } = pg;

async function check() {
  const client = new Client({ connectionString: 'postgres://postgres:postgres@127.0.0.1:5432/bos_tushar' });
  await client.connect();
  console.log('Adding column public_key to _bos_meta_packages...');
  await client.query(`ALTER TABLE "_bos_meta_packages" ADD COLUMN IF NOT EXISTS "public_key" TEXT DEFAULT ''`);
  console.log('Added column public_key.');
  await client.end();
}

check().catch(console.error);
