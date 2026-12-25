import { mount } from 'svelte'
import './app.css'
import App from './App.svelte'
import { toastStore } from './lib/bos-ui/toast/index.js'
import { purgeStoredTokens } from './lib/bos-ui/shell/shellStore.svelte.js'

purgeStoredTokens()

if (typeof window !== 'undefined') {
  // Vite chunk loading error handler (when a new version has been deployed with new chunk hashes)
  window.addEventListener('vite:preloadError', (event) => {
    console.warn('[Vite Preload] New frontend deployment detected; refreshing page.');
    const last = sessionStorage.getItem('bos_chunk_reload');
    const now = Date.now();
    if (!last || now - parseInt(last, 10) > 10000) {
      sessionStorage.setItem('bos_chunk_reload', String(now));
      window.location.reload();
    }
  });

  window.addEventListener('unhandledrejection', (event) => {
    console.error('[Unhandled Promise Rejection]', event.reason);
    const rawMsg = event?.reason?.message || (typeof event?.reason === 'string' ? event.reason : '');
    // If a stale module chunk was requested after a deploy, reload to sync with the latest build
    if (/Failed to fetch dynamically imported module/i.test(rawMsg)) {
      console.warn('[Chunk Desync] Stale module requested after build deployment; refreshing assets.');
      const last = sessionStorage.getItem('bos_chunk_reload');
      const now = Date.now();
      if (!last || now - parseInt(last, 10) > 10000) {
        sessionStorage.setItem('bos_chunk_reload', String(now));
        window.location.reload();
        return;
      }
    }
    const msg = rawMsg || 'An unexpected background error occurred';
    try {
      toastStore.push({
        tone: 'danger',
        title: 'Background Error',
        description: String(msg).slice(0, 150),
        timeout: 6000,
      });
    } catch {
      // fallback
    }
  });

  window.addEventListener('error', (event) => {
    console.error('[Global Error]', event.error || event.message);
    const msg = event?.message || 'An unexpected runtime error occurred';
    try {
      toastStore.push({
        tone: 'danger',
        title: 'Application Error',
        description: String(msg).slice(0, 150),
        timeout: 6000,
      });
    } catch {
      // fallback
    }
  });
}

function readEnvFromStorage() {
  if (typeof localStorage === 'undefined') return null
  try {
    return JSON.parse(localStorage.getItem('bos_environment') || 'null')
  } catch {
    return null
  }
}

let cachedEnvironment = readEnvFromStorage()

if (typeof window !== 'undefined') {
  window.__bos_set_env_cache = (env) => {
    cachedEnvironment = env ?? null
  }
  window.addEventListener('storage', (e) => {
    if (e.key === 'bos_environment' || e.key === null) {
      cachedEnvironment = readEnvFromStorage()
    }
  })
}

// Pre-seed environment from inlined bootstrap envelope on Tick 0 (0ms roundtrip)
if (typeof document !== 'undefined') {
  const bootstrapEl = document.getElementById('__BOS_BOOTSTRAP__')
  if (bootstrapEl && bootstrapEl.textContent) {
    try {
      const bootstrap = JSON.parse(bootstrapEl.textContent)
      window.__BOS_BOOTSTRAP__ = bootstrap
      if (bootstrap?.nodeInfo) {
        const info = bootstrap.nodeInfo
        const currentEnv = localStorage.getItem('bos_environment')
        if (!currentEnv && (info.defaultTenant || info.defaultCompany)) {
          const seeded = {
            tenantId: info.defaultTenant,
            companyName: info.defaultCompany,
          }
          localStorage.setItem('bos_environment', JSON.stringify(seeded))
          cachedEnvironment = seeded
        }
      }
    } catch (e) {
      console.warn('[main] Failed to parse bootstrap envelope:', e)
    }
  }
}

const nativeFetch = window.fetch.bind(window)
window.fetch = async (input, init = {}) => {
  const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url
  const headers = new Headers(init.headers || (typeof Request !== 'undefined' && input instanceof Request ? input.headers : undefined))
  // SEC-07: the HttpOnly `bos_session` cookie is the only credential; no bearer header from script.
  const isAuth =
    url.includes('/api/auth/login') ||
    url.includes('/api/auth/session') ||
    url.includes('/api/auth/bootstrap') ||
    url.includes('/api/auth/status') ||
    url.includes('/api/auth/passkey/') ||
    url.includes('/api/auth/totp/') ||
    url.includes('/api/health') ||
    url.includes('/LoginPage/triggers/') ||
    url.includes('/SignIn/triggers/')
  // Never attach stale tenant/company to auth endpoints — they cause false INVALID_CREDENTIALS (BM-008).
  if (url.includes('/api/') && !isAuth) {
    if (typeof window !== 'undefined' && window.__bos_shell) {
      window.__bos_shell.recordActivity();
    }
    const env = cachedEnvironment
    if (env?.tenantId && !headers.has('x-bos-tenant-id')) {
      headers.set('x-bos-tenant-id', String(env.tenantId))
    }
    if (env?.companyName && !headers.has('x-bos-company')) {
      headers.set('x-bos-company', String(env.companyName))
    }
    const previewRole = typeof window !== 'undefined' ? window.__bos_preview_role : ''
    const previewUrl = url.includes('/api/entities') || url.includes('/api/v1/pages') || url.includes('/api/pages') || url.includes('/api/queries') || url.includes('/api/views')
    if (previewRole && previewUrl && !headers.has('x-bos-preview-role')) {
      headers.set('x-bos-preview-role', String(previewRole))
    }
  }

  const res = await nativeFetch(input, { ...init, headers, credentials: init.credentials || 'same-origin' })

  // Central Authentication Guard: If any authenticated API call returns 401,
  // immediately logout and display the login screen.
  if (res.status === 401 && !isAuth) {
    if (typeof window !== 'undefined') {
      if (window.__bos_shell) {
        window.__bos_shell.signOut();
      } else {
        purgeStoredTokens();
        localStorage.removeItem('bos_user_profile');
        sessionStorage.removeItem('bos_session');
        if (window.location.pathname !== '/' && window.location.pathname !== '/index.html') {
          window.location.href = '/';
        }
      }
    }
  }

  return res
}

const app = mount(App, {
  target: document.getElementById('app'),
})

export default app
