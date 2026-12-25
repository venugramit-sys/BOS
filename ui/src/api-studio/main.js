import { mount } from 'svelte'
import '../app.css'
import ApiStudio from '$lib/api-studio/ApiStudio.svelte'
import { purgeStoredTokens } from '$lib/bos-ui/shell/shellStore.svelte.js'

purgeStoredTokens()

const nativeFetch = window.fetch.bind(window)
window.fetch = async (input, init = {}) => {
  const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url
  const headers = new Headers(init.headers || (typeof Request !== 'undefined' && input instanceof Request ? input.headers : undefined))
  // SEC-07: the HttpOnly `bos_session` cookie is the only credential; no bearer header from script.
  const isAuth =
    url.includes('/api/auth/login') ||
    url.includes('/api/auth/bootstrap') ||
    url.includes('/api/auth/status') ||
    url.includes('/api/auth/passkey/') ||
    url.includes('/api/auth/totp/') ||
    url.includes('/api/health')
  if (url.includes('/api/') && !isAuth) {
    try {
      const env = JSON.parse(localStorage.getItem('bos_environment') || 'null')
      if (env?.tenantId && !headers.has('x-bos-tenant-id')) {
        headers.set('x-bos-tenant-id', String(env.tenantId))
      }
      if (env?.companyName && !headers.has('x-bos-company')) {
        headers.set('x-bos-company', String(env.companyName))
      }
    } catch {
      // ignore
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

const app = mount(ApiStudio, {
  target: document.getElementById('app'),
  props: { isStandalone: true }
})

export default app
