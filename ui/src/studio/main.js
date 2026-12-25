import { mount } from 'svelte';
import '../app.css';
import StudioWorkspace from '../lib/components/studio/StudioWorkspace.svelte';
import { purgeStoredTokens, stripSessionSecrets } from '../lib/bos-ui/shell/shellStore.svelte.js';

purgeStoredTokens();

const nativeFetch = window.fetch.bind(window);
window.fetch = async (input, init = {}) => {
  const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url;
  const headers = new Headers(
    init.headers || (typeof Request !== 'undefined' && input instanceof Request ? input.headers : undefined)
  );
  const isAuth =
    url.includes('/api/auth/login') ||
    url.includes('/api/auth/bootstrap') ||
    url.includes('/api/auth/status') ||
    url.includes('/api/auth/passkey/') ||
    url.includes('/api/auth/totp/') ||
    url.includes('/api/health');
  if (url.includes('/api/') && !isAuth) {
    if (typeof window !== 'undefined' && window.__bos_shell) {
      window.__bos_shell.recordActivity();
    }
    try {
      const env = JSON.parse(localStorage.getItem('bos_environment') || 'null');
      if (env?.tenantId && !headers.has('x-bos-tenant-id')) {
        headers.set('x-bos-tenant-id', String(env.tenantId));
      }
      if (env?.companyName && !headers.has('x-bos-company')) {
        headers.set('x-bos-company', String(env.companyName));
      }
      const previewRole = window.__bos_preview_role || '';
      const previewUrl = url.includes('/api/entities') || url.includes('/api/v1/pages') || url.includes('/api/pages') || url.includes('/api/queries') || url.includes('/api/views');
      if (previewRole && previewUrl && !headers.has('x-bos-preview-role')) {
        headers.set('x-bos-preview-role', String(previewRole));
      }
    } catch {
      // ignore
    }
  }

  const res = await nativeFetch(input, { ...init, headers, credentials: init.credentials || 'same-origin' });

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

  return res;
};

// Strict Super Admin Access Guard
async function bootstrapStudio() {
  let isSuper = false;
  try {
    const session = JSON.parse(sessionStorage.getItem('bos_session') || 'null');
    const roles = session?.user?.roles || (session?.user?.role ? [session.user.role] : []);
    isSuper = roles.some((r) => String(r || '').toUpperCase() === 'SUPER');
  } catch {
    isSuper = false;
  }

  if (!isSuper) {
    try {
      const res = await fetch('/api/auth/session');
      if (res.ok) {
        const data = await res.json();
        const roles = data?.user?.roles || (data?.user?.role ? [data.user.role] : []);
        isSuper = roles.some((r) => String(r || '').toUpperCase() === 'SUPER');
        if (isSuper) {
          sessionStorage.setItem('bos_session', JSON.stringify(stripSessionSecrets(data)));
        }
      }
    } catch {
      // ignore
    }
  }

  if (!isSuper) {
    if (typeof window !== 'undefined') {
      window.location.href = '/';
    }
    return;
  }

  mount(StudioWorkspace, {
    target: document.getElementById('app'),
    props: {
      theme: window.matchMedia('(prefers-color-scheme: dark)').matches ? 'dark' : 'light',
    },
  });
}

bootstrapStudio();
