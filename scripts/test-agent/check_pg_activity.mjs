import pg from 'pg';
const { Client } = pg;

const client = new Client({ connectionString: 'postgres://postgres:root@127.0.0.1:5432/bos_tushar' });
await client.connect();
const res = await client.query(`
  SELECT pid, state, wait_event_type, wait_event, query 
  FROM pg_stat_activity 
  WHERE datname = 'bos_tushar' AND pid <> pg_backend_pid();
`);
console.log(res.rows);
await client.end();
