import { createBrowser, createPageSession, loginAs } from './helpers.mjs';

async function main() {
  const browser = await createBrowser();
  const { page, context } = await createPageSession(browser);

  page.on('request', req => {
    if (req.url().includes('/api/')) {
      console.log('>> [REQUEST]', req.method(), req.url());
      const h = req.headers();
      if (h['authorization']) {
        console.log('   auth header:', h['authorization'].slice(0, 25) + '...');
      } else {
        console.log('   auth header: NONE');
      }
    }
  });

  page.on('response', async res => {
    if (res.url().includes('/api/companies')) {
      console.log('<< [RESPONSE /api/companies]', res.status());
      try {
        const text = await res.text();
        console.log('   body:', text);
      } catch (e) {
        console.log('   body read err:', e.message);
      }
    }
  });

  await loginAs(page, 'user');
  await page.waitForTimeout(1000);

  const shellState = await page.evaluate(() => ({
    companies: window.__bos_shell?.companies,
    activeCompany: window.__bos_shell?.activeCompany,
    currentUser: window.__bos_shell?.currentUser
  }));
  console.log('Final Shell State in Browser:');
  console.log(JSON.stringify(shellState, null, 2));

  await browser.close();
}
main();
