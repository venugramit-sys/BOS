import pg from '../../ui/node_modules/pg/lib/index.js';
const { Client } = pg;

async function check() {
  const client = new Client({ connectionString: 'postgres://postgres:postgres@127.0.0.1:5432/bos_tushar' });
  await client.connect();
  const res = await client.query(`
    SELECT pid, state, query_start, query 
    FROM pg_stat_activity 
    WHERE datname = 'bos_tushar' AND pid <> pg_backend_pid()
  `);
  console.log('Active queries on bos_tushar:', res.rows);

  // Terminate any stuck backends if any
  for (const row of res.rows) {
    if (row.state === 'idle in transaction' || row.query.includes('ALTER') || row.query.includes('CREATE')) {
      console.log('Terminating stuck backend:', row.pid);
      await client.query(`SELECT pg_terminate_backend($1)`, [row.pid]);
    }
  }

  await client.end();
}

check().catch(console.error);
