<script>
  /**
   * Faithful template renderer from extractTemplatePreview(source).
   * density: "full" (Apply Preview) | "thumb" (auto-generated list thumbnail).
   */
  import { Sparkles, ArrowRight, Globe, LogIn, ShieldCheck, Box, Crown, Heart, Lock, User, UserPlus, Share2 } from "lucide-svelte";

  let { preview = null, density = "full" } = $props();

  const thumb = $derived(density === "thumb");

  function iconFor(name) {
    if (!name) return null;
    if (/sparkle/i.test(name)) return Sparkles;
    if (/arrow/i.test(name)) return ArrowRight;
    if (/globe|google/i.test(name)) return Globe;
    if (/shield/i.test(name)) return ShieldCheck;
    if (/log/i.test(name)) return LogIn;
    return null;
  }

  /** Pair a title label with the following mode/provider actionRow. */
  function renderNodes(nodes, limit) {
    const list = nodes || [];
    const out = [];
    for (let i = 0; i < list.length; i++) {
      const n = list[i];
      const next = list[i + 1];
      if (n.type === "label" && next?.type === "actionRow") {
        out.push({ type: "titleRow", label: n, actions: next.actions });
        i += 1;
        continue;
      }
      out.push(n);
      if (limit && out.length >= limit) break;
    }
    return out;
  }

  const nodes = $derived(renderNodes(preview?.bodyNodes, thumb ? 6 : 0));
  const footerLimit = $derived(thumb ? 2 : 99);
</script>

{#if preview}
  {#if preview.isGradientHub}
    <div class={"relative mx-auto " + (thumb ? "w-full max-w-none pointer-events-none" : "w-full max-w-xl")}>
      {#if thumb}
        <!-- Compact auto-thumbnail matching screenshot -->
        <div class="w-full rounded-lg border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-1.5 shadow-2xs overflow-hidden select-none">
          <div class="grid grid-cols-2 gap-1 min-h-[5rem] items-stretch">
            <!-- Left radiant gradient hero -->
            <div
              class="rounded-md p-1.5 text-white flex flex-col justify-between relative overflow-hidden"
              style="background: radial-gradient(circle at 15% 15%, #38bdf8 0%, transparent 45%), radial-gradient(circle at 85% 20%, #c084fc 0%, transparent 50%), radial-gradient(circle at 85% 85%, #818cf8 0%, transparent 50%), radial-gradient(circle at 15% 85%, #1e1b4b 0%, transparent 55%), linear-gradient(135deg, #1e3a8a 0%, #1e1b4b 50%, #312e81 100%);"
            >
              <div class="text-[10px] font-black text-white leading-none">*</div>
              <div class="space-y-0.5 leading-tight">
                <div class="text-[5px] text-white/80 font-normal leading-none">{preview.heroSubtitle || "You can easily"}</div>
                <div class="text-[5.5px] text-white font-bold leading-tight line-clamp-2">{preview.heroTitle || "Get access your personal hub for clarity and productivity"}</div>
              </div>
            </div>

            <!-- Right Form -->
            <div class="flex flex-col justify-between py-0.5 px-0.5 space-y-0.5">
              <div>
                <div class="text-[9px] font-black text-indigo-600 dark:text-indigo-400 leading-none">*</div>
                <div class="text-[6.5px] font-bold text-slate-900 dark:text-slate-100 leading-tight mt-0.5">Create an account</div>
                <div class="text-[4px] text-slate-400 leading-tight line-clamp-1">Access your tasks, notes, and projects anytime...</div>

                <div class="mt-1 space-y-0.5">
                  <div class="h-2 rounded border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-800 px-1 text-[4.5px] text-slate-500 flex items-center">
                    farazhaidet786@gmail.com
                  </div>
                  <div class="h-2 rounded border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-800 px-1 text-[4.5px] text-slate-400 flex items-center justify-between">
                    <span>••••••••••</span>
                    <span class="text-[4px]">👁</span>
                  </div>
                </div>
              </div>

              <div class="space-y-0.5">
                <div class="h-2.5 rounded bg-indigo-600 text-white font-semibold text-[5px] flex items-center justify-center shadow-xs">
                  Get Started
                </div>
                <div class="flex items-center gap-0.5 text-[3.5px] text-slate-400 justify-center">
                  <span class="h-px bg-slate-200 dark:bg-slate-700 flex-1"></span>
                  <span>or continue with</span>
                  <span class="h-px bg-slate-200 dark:bg-slate-700 flex-1"></span>
                </div>
                <div class="grid grid-cols-3 gap-0.5">
                  <div class="h-2 rounded-full bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-300 text-[4px] font-bold flex items-center justify-center">Bē</div>
                  <div class="h-2 rounded-full bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-300 text-[4px] font-bold flex items-center justify-center">G</div>
                  <div class="h-2 rounded-full bg-slate-100 dark:bg-slate-800 text-slate-700 dark:text-slate-300 text-[4px] font-bold flex items-center justify-center">f</div>
                </div>
              </div>
            </div>
          </div>
        </div>
      {:else}
        <!-- Full Apply Preview matching screenshot pixel-for-pixel -->
        <div class="w-full rounded-[20px] border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-4 sm:p-5 shadow-xl ring-1 ring-slate-900/5 dark:ring-white/10">
          <div class="grid grid-cols-1 md:grid-cols-2 gap-4 sm:gap-5 items-stretch">
            <!-- Left radiant gradient hero -->
            <div
              class="rounded-xl p-4 sm:p-5 text-white flex flex-col justify-between min-h-[17.5rem] sm:min-h-[18.5rem] relative overflow-hidden shadow-lg shadow-indigo-950/20"
              style="background: radial-gradient(circle at 15% 15%, #38bdf8 0%, transparent 45%), radial-gradient(circle at 85% 20%, #c084fc 0%, transparent 50%), radial-gradient(circle at 85% 85%, #818cf8 0%, transparent 50%), radial-gradient(circle at 15% 85%, #1e1b4b 0%, transparent 55%), linear-gradient(135deg, #1e3a8a 0%, #1e1b4b 50%, #312e81 100%);"
            >
              <!-- Top Asterisk -->
              <div>
                <svg class="size-6 text-white" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
                  <path d="M12 2v20M2 12h20M4.93 4.93l14.14 14.14M4.93 19.07l14.14-14.14"/>
                </svg>
              </div>

              <!-- Bottom Text -->
              <div class="space-y-1.5">
                <div class="text-[11px] sm:text-xs text-white/90 font-normal">{preview.heroSubtitle || "You can easily"}</div>
                <h2 class="text-base sm:text-lg font-bold text-white leading-tight tracking-tight">
                  {preview.heroTitle || "Get access your personal hub for clarity and productivity"}
                </h2>
              </div>
            </div>

            <!-- Right Form -->
            <div class="flex flex-col justify-between py-0.5 space-y-2.5">
              <div>
                <!-- Top Indigo Asterisk -->
                <svg class="size-5 text-indigo-600 dark:text-indigo-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
                  <path d="M12 2v20M2 12h20M4.93 4.93l14.14 14.14M4.93 19.07l14.14-14.14"/>
                </svg>

                <h3 class="text-base sm:text-lg font-bold tracking-tight text-slate-900 dark:text-slate-100 mt-1">
                  {preview.caption || "Create an account"}
                </h3>
                <p class="text-[11px] text-slate-500 dark:text-slate-400 mt-0.5 leading-relaxed">
                  {preview.instructionalText || "Access your tasks, notes, and projects anytime, anywhere - and keep everything flowing in one place."}
                </p>

                <!-- Input fields -->
                <div class="mt-2.5 space-y-2">
                  <div class="space-y-0.5">
                    <label class="text-[11px] font-semibold text-slate-800 dark:text-slate-200">Your email</label>
                    <div class="h-8 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-800/60 px-2.5 text-xs text-slate-700 dark:text-slate-200 flex items-center shadow-2xs">
                      farazhaidet786@gmail.com
                    </div>
                  </div>
                  <div class="space-y-0.5">
                    <label class="text-[11px] font-semibold text-slate-800 dark:text-slate-200">Password</label>
                    <div class="h-8 rounded-lg border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-800/60 px-2.5 text-xs text-slate-400 flex items-center justify-between shadow-2xs">
                      <span class="tracking-widest">••••••••••</span>
                      <svg class="size-3.5 text-slate-400" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                        <path d="M2.062 12.348a1 1 0 0 1 0-.696 10.75 10.75 0 0 1 19.876 0 1 1 0 .696 10.75 10.75 0 0 1-19.876 0"/>
                        <circle cx="12" cy="12" r="3"/>
                      </svg>
                    </div>
                  </div>
                </div>
              </div>

              <div class="space-y-2 pt-0.5">
                <!-- Action button -->
                <div class="h-8.5 rounded-xl bg-indigo-600 hover:bg-indigo-700 text-white font-semibold text-xs flex items-center justify-center shadow-lg shadow-indigo-500/30 cursor-pointer">
                  Get Started
                </div>

                <!-- Divider -->
                <div class="flex items-center gap-2 text-[10px] text-slate-400 select-none">
                  <span class="h-px bg-slate-200 dark:bg-slate-700 flex-1"></span>
                  <span>or continue with</span>
                  <span class="h-px bg-slate-200 dark:bg-slate-700 flex-1"></span>
                </div>

                <!-- Social SSO row -->
                <div class="grid grid-cols-3 gap-1.5">
                  <div class="h-7 rounded-full bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-slate-800 dark:text-slate-200 text-xs font-bold flex items-center justify-center cursor-pointer transition-colors shadow-2xs">
                    Bē
                  </div>
                  <div class="h-7 rounded-full bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-xs font-bold flex items-center justify-center cursor-pointer transition-colors shadow-2xs">
                    <span class="text-blue-500">G</span>
                  </div>
                  <div class="h-7 rounded-full bg-slate-100 hover:bg-slate-200 dark:bg-slate-800 dark:hover:bg-slate-700 text-slate-800 dark:text-slate-200 text-xs font-bold flex items-center justify-center cursor-pointer transition-colors shadow-2xs">
                    f
                  </div>
                </div>

                <!-- Footer switch link -->
                <div class="text-center text-[10.5px] text-slate-500 dark:text-slate-400 pt-0.5">
                  Don't have an account? <span class="font-semibold text-indigo-600 dark:text-indigo-400 hover:underline cursor-pointer">Sign up</span>
                </div>
              </div>
            </div>
          </div>
        </div>
      {/if}
    </div>
  {:else if preview.isClassBoxSplit}
    <!-- Template 1: ClassBox Minimalist Mint & Purple Split -->
    <div class={"relative mx-auto " + (thumb ? "w-full max-w-none pointer-events-none" : "w-full max-w-xl")}>
      {#if thumb}
        <div class="w-full rounded-lg border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-1.5 shadow-2xs overflow-hidden select-none">
          <div class="grid grid-cols-2 gap-1 min-h-[5.5rem] items-stretch">
            <!-- Left Form -->
            <div class="flex flex-col justify-between p-1 space-y-1">
              <div>
                <div class="text-[7.5px] font-bold text-slate-800 dark:text-slate-100">Get Started</div>
                <div class="mt-1 space-y-1">
                  <div class="border-b border-slate-200 dark:border-slate-700 pb-0.5 text-[5px] text-slate-400 flex items-center gap-1">
                    <User class="size-2 text-slate-400" />
                    <span>Username</span>
                  </div>
                  <div class="border-b border-slate-200 dark:border-slate-700 pb-0.5 text-[5px] text-slate-400 flex items-center gap-1">
                    <Lock class="size-2 text-slate-400" />
                    <span>Password</span>
                  </div>
                </div>
              </div>
              <div class="flex items-center justify-between pt-0.5">
                <span class="text-[4px] text-slate-400">Forgot Password?</span>
                <span class="px-2 py-0.5 rounded-full bg-[#2dd4bf] text-white text-[5px] font-bold shadow-2xs">SIGN IN</span>
              </div>
              <div class="text-[4.5px] text-slate-500 flex items-center gap-0.5">
                <span>↗ Visit site</span>
              </div>
            </div>

            <!-- Right Purple Brand Hero -->
            <div
              class="rounded-md p-1.5 text-white flex flex-col justify-between items-center text-center relative overflow-hidden"
              style="background: linear-gradient(135deg, #4f46e5 0%, #6d28d9 45%, #7c3aed 75%, #8b5cf6 100%);"
            >
              <div class="text-[4.5px] font-black tracking-widest text-purple-200 uppercase mt-0.5">WELCOME TO</div>
              <div class="flex flex-col items-center my-0.5">
                <div class="size-5 rounded-lg border border-white/40 flex items-center justify-center bg-white/10 backdrop-blur-xs shadow-xs mb-0.5">
                  <Box class="size-3 text-white" />
                </div>
                <div class="text-[7.5px] font-black tracking-wider text-white">CLASS BOX</div>
              </div>
              <div class="text-[4px] text-purple-100/90 leading-tight line-clamp-2 px-1">
                Everything is always integrated with your college's online handouts
              </div>
              <div class="text-[3.5px] text-purple-300/80 font-mono tracking-tighter">BY HAPPY CODE | DESIGN BY GPUX</div>
            </div>
          </div>
        </div>
      {:else}
        <div class="w-full rounded-[24px] border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-2xl">
          <div class="grid grid-cols-1 md:grid-cols-2 gap-6 items-stretch">
            <!-- Left Form -->
            <div class="flex flex-col justify-between py-2 space-y-4">
              <div>
                <h3 class="text-2xl font-bold text-slate-900 dark:text-slate-100">Get Started</h3>
                <div class="mt-6 space-y-4">
                  <div class="border-b border-slate-200 dark:border-slate-700 pb-2 flex items-center gap-2">
                    <User class="size-4 text-slate-400" />
                    <input type="text" placeholder="Username" disabled class="w-full bg-transparent text-sm text-slate-700 outline-none" />
                  </div>
                  <div class="border-b border-slate-200 dark:border-slate-700 pb-2 flex items-center gap-2">
                    <Lock class="size-4 text-slate-400" />
                    <input type="password" placeholder="Password" disabled class="w-full bg-transparent text-sm text-slate-700 outline-none" />
                  </div>
                </div>
              </div>
              <div class="flex items-center justify-between pt-2">
                <span class="text-xs text-slate-500 hover:underline cursor-pointer">Forgot Password?</span>
                <button type="button" class="h-10 px-6 rounded-full bg-[#2dd4bf] hover:bg-[#14b8a6] text-white font-bold text-xs tracking-wider shadow-md shadow-teal-500/20">
                  SIGN IN
                </button>
              </div>
              <div class="pt-2">
                <button type="button" class="inline-flex items-center gap-1.5 px-3 py-1.5 rounded-lg border border-slate-200 dark:border-slate-800 text-xs text-slate-600 dark:text-slate-300 font-medium bg-slate-50 dark:bg-slate-800">
                  <span>↗ Visit site</span>
                </button>
              </div>
            </div>

            <!-- Right Purple Brand Hero -->
            <div
              class="rounded-2xl p-8 text-white flex flex-col justify-between items-center text-center min-h-[22rem] shadow-xl relative overflow-hidden"
              style="background: linear-gradient(135deg, #4f46e5 0%, #6d28d9 45%, #7c3aed 75%, #8b5cf6 100%);"
            >
              <span class="text-xs font-black tracking-widest text-purple-200 uppercase">WELCOME TO</span>
              <div class="flex flex-col items-center my-4">
                <div class="size-16 rounded-2xl border border-white/40 flex items-center justify-center bg-white/10 backdrop-blur-md shadow-lg mb-3">
                  <Box class="size-9 text-white" />
                </div>
                <h2 class="text-2xl font-black tracking-wider text-white">CLASS BOX</h2>
              </div>
              <p class="text-xs text-purple-100 max-w-xs leading-relaxed">
                Everything is always integrated with your college's online handouts
              </p>
              <span class="text-[10px] text-purple-300/80 font-mono tracking-wider">BY HAPPY CODE | DESIGN BY GPUX</span>
            </div>
          </div>
        </div>
      {/if}
    </div>

  {:else if preview.isWorkspaceBlueSplit}
    <!-- Template 2: Vibrant Blue 3D Workspace Split -->
    <div class={"relative mx-auto " + (thumb ? "w-full max-w-none pointer-events-none" : "w-full max-w-xl")}>
      {#if thumb}
        <div class="w-full rounded-lg border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-1.5 shadow-2xs overflow-hidden select-none">
          <div class="grid grid-cols-2 gap-1 min-h-[5.5rem] items-stretch">
            <!-- Left Blue Hero -->
            <div
              class="rounded-md p-1.5 text-white flex flex-col justify-between relative overflow-hidden"
              style="background: linear-gradient(145deg, #3b82f6 0%, #2563eb 50%, #1d4ed8 100%);"
            >
              <div class="space-y-0.5">
                <div class="text-[6.5px] font-bold text-white leading-tight">Simplify management with our dashboard</div>
                <div class="text-[4px] text-blue-100/90 leading-tight line-clamp-2">Simplify your e-commerce management with our user friendly admin dashboard</div>
              </div>
              <div class="h-6 rounded bg-blue-400/20 flex items-center justify-center text-[10px]">
                👨‍💻 🖥️
              </div>
            </div>

            <!-- Right Form -->
            <div class="flex flex-col justify-between py-0.5 px-1 space-y-0.5">
              <div>
                <div class="flex items-center gap-1">
                  <div class="size-2 rounded-full bg-[#4361ee]"></div>
                  <span class="text-[5.5px] font-bold text-slate-800 dark:text-slate-100">Logoipsum</span>
                </div>
                <div class="text-[6.5px] font-bold text-slate-900 dark:text-slate-100 mt-0.5">Welcome Back</div>
                <div class="text-[4px] text-slate-400">Please Login to your account</div>
                <div class="mt-1 space-y-0.5">
                  <div class="h-2 rounded border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-800 px-1 text-[4.5px] text-slate-400 flex items-center">
                    Email
                  </div>
                  <div class="h-2 rounded border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-800 px-1 text-[4.5px] text-slate-400 flex items-center justify-between">
                    <span>Password</span>
                    <span class="text-[4px]">👁</span>
                  </div>
                </div>
              </div>
              <div class="space-y-0.5">
                <div class="h-2.5 rounded bg-[#4361ee] text-white font-semibold text-[5px] flex items-center justify-center">
                  Login
                </div>
                <div class="grid grid-cols-2 gap-0.5 pt-0.5">
                  <div class="h-2 rounded border border-slate-200 text-slate-600 text-[4px] font-medium flex items-center justify-center gap-0.5">
                    <span>f</span> Facebook
                  </div>
                  <div class="h-2 rounded border border-slate-200 text-slate-600 text-[4px] font-medium flex items-center justify-center gap-0.5">
                    <span>G</span> Google
                  </div>
                </div>
              </div>
            </div>
          </div>
        </div>
      {:else}
        <div class="w-full rounded-[24px] border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-2xl">
          <div class="grid grid-cols-1 md:grid-cols-2 gap-6 items-stretch">
            <!-- Left Blue Hero -->
            <div
              class="rounded-2xl p-6 text-white flex flex-col justify-between min-h-[22rem] shadow-xl relative overflow-hidden"
              style="background: linear-gradient(145deg, #3b82f6 0%, #2563eb 50%, #1d4ed8 100%);"
            >
              <div>
                <h2 class="text-2xl font-bold leading-tight">Simplify management with our dashboard</h2>
                <p class="text-xs text-blue-100/90 mt-2 leading-relaxed">
                  Simplify your e-commerce management with our user friendly admin dashboard
                </p>
              </div>
              <div class="py-4 flex justify-center">
                <div class="w-48 h-32 rounded-xl bg-blue-500/20 backdrop-blur-xs border border-white/20 flex flex-col items-center justify-center text-4xl shadow-inner">
                  <span>👨‍💻</span>
                  <span class="text-[10px] text-blue-100 font-mono mt-1">Admin Dashboard Workspace</span>
                </div>
              </div>
            </div>

            <!-- Right Form -->
            <div class="flex flex-col justify-between py-2 space-y-4">
              <div>
                <div class="flex items-center gap-2">
                  <div class="size-4 rounded-full bg-[#4361ee]"></div>
                  <span class="text-sm font-bold text-slate-800 dark:text-slate-100">Logoipsum</span>
                </div>
                <h3 class="text-2xl font-bold text-slate-900 dark:text-slate-100 mt-2">Welcome Back</h3>
                <p class="text-xs text-slate-500">Please Login to your account</p>

                <div class="mt-4 space-y-3">
                  <div>
                    <label class="text-xs text-slate-600 dark:text-slate-300 font-medium">Email</label>
                    <input type="email" placeholder="name@company.com" disabled class="mt-1 w-full h-10 px-3 rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-800/50 text-sm" />
                  </div>
                  <div>
                    <div class="flex items-center justify-between">
                      <label class="text-xs text-slate-600 dark:text-slate-300 font-medium">Password</label>
                      <span class="text-xs text-slate-400 hover:underline cursor-pointer">Forgot Password</span>
                    </div>
                    <input type="password" placeholder="••••••••" disabled class="mt-1 w-full h-10 px-3 rounded-lg border border-slate-200 dark:border-slate-800 bg-slate-50/50 dark:bg-slate-800/50 text-sm" />
                  </div>
                </div>
              </div>

              <div class="space-y-3 pt-2">
                <button type="button" class="w-full h-11 rounded-lg bg-[#4361ee] text-white font-semibold text-sm shadow-md shadow-blue-500/20">
                  Login
                </button>
                <div class="flex items-center gap-2 text-xs text-slate-400 justify-center">
                  <span class="h-px bg-slate-200 dark:bg-slate-700 flex-1"></span>
                  <span>or Login with</span>
                  <span class="h-px bg-slate-200 dark:bg-slate-700 flex-1"></span>
                </div>
                <div class="grid grid-cols-2 gap-3">
                  <button type="button" class="h-10 rounded-lg border border-slate-200 dark:border-slate-800 font-medium text-xs text-slate-700 dark:text-slate-200 flex items-center justify-center gap-2">
                    <span class="font-bold text-blue-600">f</span> Facebook
                  </button>
                  <button type="button" class="h-10 rounded-lg border border-slate-200 dark:border-slate-800 font-medium text-xs text-slate-700 dark:text-slate-200 flex items-center justify-center gap-2">
                    <span class="font-bold text-red-500">G</span> Google
                  </button>
                </div>
              </div>
            </div>
          </div>
        </div>
      {/if}
    </div>

  {:else if preview.isThinkerAvatarSplit}
    <!-- Template 3: Modern 3D Thinker Avatar Split -->
    <div class={"relative mx-auto " + (thumb ? "w-full max-w-none pointer-events-none" : "w-full max-w-xl")}>
      {#if thumb}
        <div class="w-full rounded-lg border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-1.5 shadow-2xs overflow-hidden select-none">
          <div class="grid grid-cols-2 gap-1 min-h-[5.5rem] items-stretch">
            <!-- Left Avatar -->
            <div class="rounded-md bg-[#dbeafe] flex items-center justify-center text-xl">
              🧑‍💻
            </div>
            <!-- Right Form -->
            <div class="flex flex-col justify-between py-0.5 px-1 space-y-0.5">
              <div>
                <div class="text-[7px] font-bold text-slate-900 dark:text-slate-100">Sign In</div>
                <div class="text-[4px] text-slate-400">Unlock you world.</div>
                <div class="mt-1 space-y-0.5">
                  <div class="h-2 rounded border border-slate-200 dark:border-slate-700 px-1 text-[4px] text-slate-400 flex items-center">
                    * Email
                  </div>
                  <div class="h-2 rounded border border-slate-200 dark:border-slate-700 px-1 text-[4px] text-slate-400 flex items-center justify-between">
                    <span>* Password</span>
                    <span class="text-[4px]">👁</span>
                  </div>
                </div>
              </div>
              <div class="space-y-0.5">
                <div class="h-2.5 rounded bg-[#2563eb] text-white font-semibold text-[5px] flex items-center justify-center">
                  Sign In
                </div>
                <div class="h-2 rounded border border-slate-200 text-slate-700 text-[4px] font-medium flex items-center justify-center">
                  Create an account
                </div>
              </div>
            </div>
          </div>
        </div>
      {:else}
        <div class="w-full rounded-[24px] border border-slate-200/90 dark:border-slate-800 bg-white dark:bg-slate-900 p-6 shadow-2xl">
          <div class="grid grid-cols-1 md:grid-cols-2 gap-6 items-stretch">
            <!-- Left Avatar -->
            <div class="rounded-2xl bg-[#dbeafe] p-6 flex flex-col items-center justify-center min-h-[20rem] shadow-inner">
              <span class="text-6xl">🧑‍💻</span>
              <span class="text-xs text-blue-600 font-semibold mt-4">Creator Studio Portal</span>
            </div>
            <!-- Right Form -->
            <div class="flex flex-col justify-between py-2 space-y-4">
              <div>
                <h3 class="text-2xl font-bold text-slate-900 dark:text-slate-100">Sign In</h3>
                <p class="text-xs text-slate-500">Unlock you world.</p>
                <div class="mt-6 space-y-3">
                  <div>
                    <label class="text-xs text-rose-500 font-medium">* Email</label>
                    <input type="email" placeholder="Enter your email" disabled class="mt-1 w-full h-10 px-3 rounded-lg border border-slate-200 dark:border-slate-800 bg-white text-sm" />
                  </div>
                  <div>
                    <label class="text-xs text-rose-500 font-medium">* Password</label>
                    <input type="password" placeholder="Enter your password" disabled class="mt-1 w-full h-10 px-3 rounded-lg border border-slate-200 dark:border-slate-800 bg-white text-sm" />
                  </div>
                </div>
              </div>
              <div class="space-y-2 pt-2">
                <button type="button" class="w-full h-11 rounded-xl bg-[#2563eb] text-white font-semibold text-sm shadow-md shadow-blue-500/20">
                  Sign In
                </button>
                <button type="button" class="w-full h-10 rounded-xl border border-slate-200 text-slate-700 font-medium text-xs bg-white hover:bg-slate-50">
                  Create an account
                </button>
              </div>
            </div>
          </div>
        </div>
      {/if}
    </div>

  {:else if preview.isPastelClayMascot}
    <!-- Template 4: Pastel 3D Clay Mascot Login -->
    <div class={"relative mx-auto " + (thumb ? "w-full max-w-none pointer-events-none" : "w-full max-w-md")}>
      {#if thumb}
        <div class="w-full rounded-lg border border-purple-200/80 bg-gradient-to-b from-purple-100/50 via-pink-50/40 to-purple-100/60 p-1.5 shadow-2xs overflow-hidden select-none flex flex-col items-center">
          <!-- Mascot Header -->
          <div class="flex items-center gap-1 -mb-1 z-10">
            <span class="text-sm">👧</span>
            <div class="size-2 rounded-full bg-purple-400 text-white text-[4px] flex items-center justify-center">✓</div>
          </div>
          <!-- Clay Card -->
          <div class="w-full rounded-md bg-white p-1.5 shadow-md border border-purple-100 text-center space-y-1">
            <div class="text-[7px] font-black text-slate-800">Welcome Back!</div>
            <div class="text-[4px] text-slate-400 -mt-0.5">Login to continue</div>
            <div class="space-y-0.5 text-left">
              <div class="h-2 rounded-full border border-purple-100 bg-purple-50/50 px-1 text-[4px] text-slate-400 flex items-center gap-0.5">
                <span>👤</span> Username / Email
              </div>
              <div class="h-2 rounded-full border border-purple-100 bg-purple-50/50 px-1 text-[4px] text-slate-400 flex items-center gap-0.5">
                <span>🔒</span> Password
              </div>
            </div>
            <div class="h-2.5 rounded-full bg-gradient-to-r from-pink-400 via-purple-500 to-indigo-500 text-white font-bold text-[5px] flex items-center justify-center shadow-xs">
              Login
            </div>
            <div class="flex justify-center gap-1 pt-0.5">
              <div class="size-2.5 rounded-full bg-white shadow-xs border border-slate-100 text-[4px] flex items-center justify-center">G</div>
              <div class="size-2.5 rounded-full bg-white shadow-xs border border-slate-100 text-[4px] flex items-center justify-center"></div>
              <div class="size-2.5 rounded-full bg-white shadow-xs border border-slate-100 text-[4px] flex items-center justify-center">f</div>
            </div>
          </div>
        </div>
      {:else}
        <div class="w-full rounded-[28px] border border-purple-200/80 bg-gradient-to-b from-purple-100/60 via-pink-50/50 to-purple-100/70 p-6 shadow-2xl flex flex-col items-center">
          <!-- Mascot Header -->
          <div class="flex items-center gap-2 -mb-4 z-10">
            <div class="size-16 rounded-full bg-purple-200/60 border border-white flex items-center justify-center text-3xl shadow-lg">
              👧
            </div>
            <div class="size-7 rounded-full bg-purple-500 text-white text-xs flex items-center justify-center shadow-md">✓</div>
          </div>
          <!-- Clay Card -->
          <div class="w-full rounded-2xl bg-white p-6 shadow-xl border border-purple-100 text-center space-y-4 pt-8">
            <div>
              <h3 class="text-xl font-black text-slate-800">Welcome Back!</h3>
              <p class="text-xs text-slate-400 mt-0.5">Login to continue</p>
            </div>
            <div class="space-y-3 text-left">
              <div class="h-11 rounded-full border border-purple-100 bg-purple-50/30 px-4 flex items-center gap-2.5 shadow-inner">
                <User class="size-4 text-purple-400" />
                <input type="text" placeholder="Username / Email" disabled class="w-full bg-transparent text-xs outline-none" />
              </div>
              <div class="h-11 rounded-full border border-purple-100 bg-purple-50/30 px-4 flex items-center gap-2.5 shadow-inner">
                <Lock class="size-4 text-purple-400" />
                <input type="password" placeholder="••••••••" disabled class="w-full bg-transparent text-xs outline-none" />
              </div>
            </div>
            <button type="button" class="w-full h-11 rounded-full bg-gradient-to-r from-pink-400 via-purple-500 to-indigo-500 text-white font-bold text-xs tracking-wider shadow-lg shadow-purple-500/25">
              Login
            </button>
            <div class="flex items-center gap-2 text-xs text-slate-400 justify-center">
              <span class="h-px bg-slate-100 flex-1"></span>
              <span>or continue with</span>
              <span class="h-px bg-slate-100 flex-1"></span>
            </div>
            <div class="flex justify-center gap-3">
              <div class="size-10 rounded-full bg-white shadow-md border border-slate-100 font-bold text-slate-700 flex items-center justify-center cursor-pointer">G</div>
              <div class="size-10 rounded-full bg-white shadow-md border border-slate-100 font-bold text-slate-700 flex items-center justify-center cursor-pointer"></div>
              <div class="size-10 rounded-full bg-white shadow-md border border-slate-100 font-bold text-blue-600 flex items-center justify-center cursor-pointer">f</div>
            </div>
            <p class="text-xs text-slate-400">Don't have an account? <span class="text-purple-600 font-semibold cursor-pointer">Sign Up</span></p>
          </div>
        </div>
      {/if}
    </div>

  {:else if preview.isAnimeClayCompanion}
    <!-- Template 5: Clay Anime Boy & Puppy Adventure Login -->
    <div class={"relative mx-auto " + (thumb ? "w-full max-w-none pointer-events-none" : "w-full max-w-md")}>
      {#if thumb}
        <div class="w-full rounded-lg border border-blue-200/80 bg-gradient-to-b from-blue-100/50 via-sky-50/40 to-blue-100/60 p-1.5 shadow-2xs overflow-hidden select-none flex flex-col items-center">
          <!-- Mascot Header -->
          <div class="flex items-center gap-1 -mb-1 z-10">
            <span class="text-[6px]">👑</span>
            <span class="text-sm">👦🐕</span>
          </div>
          <!-- Clay Card -->
          <div class="w-full rounded-md bg-white p-1.5 shadow-md border border-blue-100 text-center space-y-1">
            <div class="text-[7.5px] font-black text-blue-700">Welcome Back</div>
            <div class="text-[4px] text-slate-400 -mt-0.5">Login to continue your journey</div>
            <div class="space-y-0.5 text-left">
              <div class="h-2 rounded-full border border-blue-100 bg-blue-50/50 px-1 text-[4px] text-slate-500 flex items-center gap-0.5">
                <span class="size-1.5 rounded-full bg-blue-600 text-white text-[3px] flex items-center justify-center">👤</span>
                Email or Username
              </div>
              <div class="h-2 rounded-full border border-blue-100 bg-blue-50/50 px-1 text-[4px] text-slate-500 flex items-center gap-0.5">
                <span class="size-1.5 rounded-full bg-blue-600 text-white text-[3px] flex items-center justify-center">🔒</span>
                Password
              </div>
            </div>
            <div class="h-2.5 rounded-full bg-[#2563eb] text-white font-bold text-[5px] flex items-center justify-center shadow-xs">
              Login →
            </div>
            <div class="flex justify-center gap-1 pt-0.5">
              <div class="size-2.5 rounded-full bg-white shadow-xs border border-slate-100 text-[4px] flex items-center justify-center">G</div>
              <div class="size-2.5 rounded-full bg-white shadow-xs border border-slate-100 text-[4px] flex items-center justify-center"></div>
              <div class="size-2.5 rounded-full bg-white shadow-xs border border-slate-100 text-[4px] flex items-center justify-center">f</div>
            </div>
          </div>
        </div>
      {:else}
        <div class="w-full rounded-[28px] border border-blue-200/80 bg-gradient-to-b from-blue-100/60 via-sky-50/50 to-blue-100/70 p-6 shadow-2xl flex flex-col items-center">
          <!-- Mascot Header -->
          <div class="flex flex-col items-center -mb-4 z-10">
            <span class="text-sm text-amber-500 mb-0.5">👑</span>
            <div class="flex items-center gap-2">
              <div class="size-14 rounded-full bg-blue-200/60 border border-white flex items-center justify-center text-3xl shadow-lg">👦</div>
              <div class="size-12 rounded-full bg-amber-100 border border-white flex items-center justify-center text-2xl shadow-lg">🐕</div>
            </div>
          </div>
          <!-- Clay Card -->
          <div class="w-full rounded-2xl bg-white p-6 shadow-xl border border-blue-100 text-center space-y-4 pt-8">
            <div>
              <h3 class="text-2xl font-black text-blue-700">Welcome Back</h3>
              <p class="text-xs text-slate-400 mt-0.5">Login to continue your journey</p>
            </div>
            <div class="space-y-3 text-left">
              <div class="h-11 rounded-full border border-blue-100 bg-blue-50/30 px-3 flex items-center gap-2.5 shadow-inner">
                <div class="size-6 rounded-full bg-blue-600 text-white flex items-center justify-center"><User class="size-3.5" /></div>
                <input type="text" placeholder="Email or Username" disabled class="w-full bg-transparent text-xs outline-none" />
              </div>
              <div class="h-11 rounded-full border border-blue-100 bg-blue-50/30 px-3 flex items-center gap-2.5 shadow-inner">
                <div class="size-6 rounded-full bg-blue-600 text-white flex items-center justify-center"><Lock class="size-3.5" /></div>
                <input type="password" placeholder="••••••••" disabled class="w-full bg-transparent text-xs outline-none" />
              </div>
            </div>
            <button type="button" class="w-full h-11 rounded-full bg-[#2563eb] text-white font-bold text-xs tracking-wider shadow-lg shadow-blue-500/25">
              Login &rarr;
            </button>
            <div class="flex items-center gap-2 text-xs text-slate-400 justify-center">
              <span class="h-px bg-slate-100 flex-1"></span>
              <span>or continue with</span>
              <span class="h-px bg-slate-100 flex-1"></span>
            </div>
            <div class="flex justify-center gap-3">
              <div class="size-10 rounded-full bg-white shadow-md border border-slate-100 font-bold text-slate-700 flex items-center justify-center cursor-pointer">G</div>
              <div class="size-10 rounded-full bg-white shadow-md border border-slate-100 font-bold text-slate-700 flex items-center justify-center cursor-pointer"></div>
              <div class="size-10 rounded-full bg-white shadow-md border border-slate-100 font-bold text-blue-600 flex items-center justify-center cursor-pointer">f</div>
            </div>
            <p class="text-xs text-slate-400">Don't have an account? <span class="text-blue-600 font-semibold cursor-pointer">Sign Up</span></p>
          </div>
        </div>
      {/if}
    </div>
  {:else}
  <div class={"relative mx-auto " + (thumb ? "w-full max-w-none pointer-events-none" : "w-full max-w-md")}>
    {#if preview.hideDialogChrome}
      <div
        class={"absolute inset-0 bg-gradient-to-tr from-indigo-500/15 via-purple-500/20 to-pink-500/15 blur-sm " +
          (thumb ? "rounded-md" : "rounded-2xl")}
      ></div>
    {/if}
    <div
      class={"relative overflow-hidden " +
        (preview.hideDialogChrome
          ? thumb
            ? "rounded-md border border-white/60 dark:border-slate-700/80 bg-white/85 dark:bg-slate-900/85 backdrop-blur-md shadow-xs"
            : "rounded-xl border border-white/60 dark:border-slate-700/80 bg-white/85 dark:bg-slate-900/85 backdrop-blur-md shadow-md"
          : thumb
            ? "rounded-md border border-slate-200/90 bg-white shadow-xs dark:border-slate-800 dark:bg-slate-900"
            : "rounded-2xl border border-slate-200/90 bg-white shadow-xl ring-1 ring-slate-900/5 dark:border-slate-800 dark:bg-slate-900 dark:ring-white/10") +
        (preview.hasSplit && !thumb ? " max-w-xl" : "")}
    >
      {#if preview.showHeader && !preview.hideDialogChrome}
        <div class={thumb ? "px-1.5 pt-1.5 pb-1 border-b border-slate-100 dark:border-slate-800" : "px-5 pt-5 pb-2 space-y-1 border-b border-slate-100 dark:border-slate-800"}>
          <h3 class={"font-bold text-slate-900 dark:text-slate-100 tracking-tight truncate " + (thumb ? "text-[8px]" : "text-sm")}>
            {preview.caption}
          </h3>
          {#if preview.instructionalText && !thumb}
            <p class="text-[11px] text-slate-500 dark:text-slate-400 leading-relaxed">{preview.instructionalText}</p>
          {/if}
        </div>
      {/if}

      <div class={thumb ? "px-1.5 py-1.5 space-y-1" : preview.hideDialogChrome ? "px-4 py-4 space-y-2.5" : "px-5 py-4 space-y-3"}>
        {#if preview.hasSplit}
          {@const left = preview.splitLeft}
          {@const right = preview.splitRight}
          <div class={"grid grid-cols-2 overflow-hidden border border-slate-200 dark:border-slate-700 " + (thumb ? "gap-0.5 rounded min-h-[3.75rem]" : "gap-3 rounded-xl min-h-[9rem]")}>
            <!-- Left Hero/Brand Pane -->
            <div class={"bg-slate-900 text-slate-100 flex flex-col justify-between " + (thumb ? "p-1.5 space-y-1" : "p-4 space-y-2")}>
              <div>
                <span class={"font-bold uppercase tracking-wider text-indigo-400 block truncate " + (thumb ? "text-[6px]" : "text-[10px]")}>
                  {left?.caption || "Enterprise Portal"}
                </span>
                {#if left?.instructionalText && !thumb}
                  <p class="text-[10px] text-slate-400 mt-1 line-clamp-3 leading-relaxed">
                    {left.instructionalText}
                  </p>
                {/if}
              </div>
              <div class="flex items-center gap-1 opacity-70">
                <span class={"rounded bg-indigo-500/20 text-indigo-300 font-mono " + (thumb ? "text-[5px] px-1 py-px" : "text-[9px] px-1.5 py-0.5")}>
                  Verified TLS 1.3
                </span>
              </div>
            </div>

            <!-- Right Form/Credentials Pane -->
            <div class={"bg-white dark:bg-slate-900 flex flex-col justify-between " + (thumb ? "p-1.5 space-y-1" : "p-4 space-y-2.5")}>
              <div class="space-y-1">
                <span class={"font-semibold text-slate-800 dark:text-slate-100 truncate block " + (thumb ? "text-[7px]" : "text-xs")}>
                  {right?.caption || preview.caption}
                </span>
                {#each (right?.fields || preview.fields || []).slice(0, thumb ? 2 : 4) as f}
                  <div
                    class={"rounded border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-800/50 flex items-center text-slate-400 truncate " +
                      (thumb ? "h-2.5 px-1 text-[6px]" : "h-6 px-2 text-[10px]")}
                  >
                    {f.placeholder || f.caption || f.name}
                  </div>
                {/each}
              </div>
              {#if !thumb}
                <div class="h-6 rounded bg-indigo-600 text-white font-medium text-[10px] flex items-center justify-center shadow-xs">
                  Sign In
                </div>
              {/if}
            </div>
          </div>
        {:else if nodes.length === 0}
          <div class={"text-center " + (thumb ? "py-1 space-y-0.5" : "py-3 space-y-1")}>
            <div class={"font-bold text-slate-800 dark:text-slate-100 " + (thumb ? "text-[8px]" : "text-xs")}>{preview.caption}</div>
            {#if preview.instructionalText}
              <p class={"text-slate-500 line-clamp-2 " + (thumb ? "text-[6px] px-0.5" : "text-[10px]")}>
                {preview.instructionalText}
              </p>
            {/if}
          </div>
        {:else}
          {#each nodes as node}
            {#if node.type === "titleRow"}
              {@const IconComp = iconFor(node.label.icon)}
              <div class="flex items-center justify-between gap-1">
                <div class="flex items-center gap-0.5 min-w-0">
                  {#if IconComp && !thumb}<IconComp class="size-3.5 shrink-0 text-indigo-500" />{/if}
                  {#if IconComp && thumb}<IconComp class="size-2 shrink-0 text-indigo-500" />{/if}
                  <span class={"font-bold text-slate-800 dark:text-slate-100 truncate " + (thumb ? "text-[7px]" : "text-xs")}>
                    {node.label.caption}
                  </span>
                </div>
                <div class={"flex rounded bg-slate-100 dark:bg-slate-800 shrink-0 " + (thumb ? "gap-px p-px" : "gap-0.5 p-0.5")}>
                  {#each node.actions.slice(0, thumb ? 2 : 99) as a, idx}
                    <div
                      class={"rounded font-medium " +
                        (thumb ? "text-[5px] px-0.5 py-px" : "text-[9px] px-1.5 py-0.5") +
                        " " +
                        (idx === 0
                          ? "bg-white dark:bg-slate-700 shadow-2xs text-slate-800 dark:text-slate-100"
                          : "text-slate-400")}
                    >
                      {a.caption}
                    </div>
                  {/each}
                </div>
              </div>
            {:else if node.type === "label"}
              {@const IconComp = iconFor(node.icon)}
              <div class="flex items-center gap-0.5 text-slate-900 dark:text-slate-100">
                {#if IconComp}<IconComp class={thumb ? "size-2 text-indigo-500" : "size-4 text-indigo-500"} />{/if}
                <span class={"font-bold truncate " + (thumb ? "text-[7px]" : "text-xs")}>{node.caption}</span>
              </div>
            {:else if node.type === "actionRow"}
              <div class={"flex rounded bg-slate-100 dark:bg-slate-800 " + (thumb ? "gap-px p-px" : "gap-0.5 p-0.5")}>
                {#each node.actions.slice(0, thumb ? 3 : 99) as a, idx}
                  <div
                    class={"flex-1 rounded font-medium flex items-center justify-center truncate " +
                      (thumb ? "h-3 text-[5px] px-0.5" : "h-7 text-[10px] gap-1") +
                      " " +
                      (idx === 0
                        ? "bg-white dark:bg-slate-700 shadow-2xs text-slate-800 dark:text-slate-100"
                        : "text-slate-400")}
                  >
                    <span class="truncate">{a.caption}</span>
                  </div>
                {/each}
              </div>
            {:else if node.type === "field"}
              <div class={thumb ? "space-y-px" : "space-y-0.5"}>
                {#if node.showCaption !== false && !thumb}
                  <div class="text-[10px] font-medium text-slate-500">{node.caption}</div>
                {/if}
                <div
                  class={"rounded border border-slate-200/80 dark:border-slate-700 bg-slate-50/50 dark:bg-slate-800/40 flex items-center text-slate-400 truncate " +
                    (thumb ? "h-3 px-1 text-[6px]" : "h-7 px-2 text-[10px]")}
                >
                  {node.placeholder || node.caption || node.name}
                </div>
              </div>
            {:else if node.type === "repeater"}
              <div class={"border border-slate-200 dark:border-slate-700 overflow-hidden " + (thumb ? "rounded" : "rounded-lg shadow-2xs")}>
                <div class={"bg-slate-100/90 dark:bg-slate-800 border-b border-slate-200 dark:border-slate-700 flex items-center " + (thumb ? "px-1 py-0.5" : "px-3 py-1.5")}>
                  {#each (node.columns || []).slice(0, thumb ? 3 : 5) as col}
                    <div class={"font-semibold text-slate-700 dark:text-slate-300 flex-1 truncate " + (thumb ? "text-[6px]" : "text-[10px]")}>
                      {col.caption || col.name}
                    </div>
                  {/each}
                </div>
                <div class="divide-y divide-slate-100 dark:divide-slate-800 bg-white dark:bg-slate-900">
                  {#each [1, 2, 3].slice(0, thumb ? 2 : 3) as rowIdx}
                    <div class={"flex items-center hover:bg-slate-50/50 dark:hover:bg-slate-800/40 " + (thumb ? "px-1 py-0.5" : "px-3 py-1.5")}>
                      {#each (node.columns || []).slice(0, thumb ? 3 : 5) as col, colIdx}
                        <div class={"flex-1 truncate " + (thumb ? "text-[5px]" : "text-[10px]")}>
                          {#if colIdx === 0}
                            <span class="font-mono text-indigo-600 dark:text-indigo-400 font-medium">{`REC-00${rowIdx}`}</span>
                          {:else}
                            <span class="text-slate-400 dark:text-slate-500">{`Sample ${col.caption || col.name}`}</span>
                          {/if}
                        </div>
                      {/each}
                    </div>
                  {/each}
                </div>
              </div>
            {:else if node.type === "group"}
              <div class={"border border-slate-200 dark:border-slate-700 bg-white dark:bg-slate-900/60 " + (thumb ? "rounded p-1 space-y-1" : "rounded-lg p-3 space-y-2.5 shadow-2xs")}>
                <div class={"flex items-center justify-between border-b border-slate-100 dark:border-slate-800 pb-1 " + (thumb ? "text-[6px]" : "text-[11px]")}>
                  <div class="flex items-center gap-1 font-bold uppercase tracking-wider text-slate-700 dark:text-slate-300 truncate">
                    <span class="size-1.5 rounded-full bg-indigo-500"></span>
                    <span>{node.caption || node.name}</span>
                  </div>
                  {#if !thumb && node.fields}
                    <span class="text-[9px] text-slate-400 font-normal">{node.fields.length} fields</span>
                  {/if}
                </div>
                <div class={"grid " + (thumb ? "grid-cols-1 gap-1" : "grid-cols-2 gap-2")}>
                  {#each (node.fields || []).slice(0, thumb ? 2 : 6) as f}
                    <div class={thumb ? "space-y-px" : "space-y-0.5"}>
                      {#if !thumb}
                        <div class="text-[10px] font-medium text-slate-600 dark:text-slate-400 truncate">
                          {f.caption || f.name}{#if f.required}<span class="text-rose-500 ml-0.5">*</span>{/if}
                        </div>
                      {/if}
                      <div
                        class={"rounded border border-slate-200/90 dark:border-slate-700 bg-slate-50/70 dark:bg-slate-800/40 flex items-center text-slate-400 truncate " +
                          (thumb ? "h-2.5 px-1 text-[6px]" : "h-6 px-2 text-[10px]")}
                      >
                        {f.placeholder || f.caption || f.name}
                      </div>
                    </div>
                  {/each}
                </div>
              </div>
            {:else if node.type === "headline"}
              <div class={"rounded-lg bg-gradient-to-r from-indigo-500/10 via-purple-500/10 to-transparent border border-indigo-200/60 dark:border-indigo-800/50 " + (thumb ? "p-1 space-y-0.5" : "p-3 space-y-1")}>
                <div class={"font-bold text-indigo-900 dark:text-indigo-200 truncate " + (thumb ? "text-[7px]" : "text-xs")}>
                  {node.caption}
                </div>
                {#if node.instructionalText}
                  <div class={"text-slate-600 dark:text-slate-400 leading-relaxed " + (thumb ? "text-[5px] line-clamp-1" : "text-[10px]")}>
                    {node.instructionalText}
                  </div>
                {/if}
              </div>
            {:else if node.type === "card"}
              <div class={"border border-slate-200 dark:border-slate-700 " + (thumb ? "rounded p-1 space-y-0.5" : "rounded-lg p-3 space-y-2")}>
                {#if node.caption}
                  <div class={"font-bold uppercase tracking-wider text-slate-500 truncate " + (thumb ? "text-[6px]" : "text-[10px]")}>
                    {node.caption}
                  </div>
                {/if}
                {#each (node.fields || []).slice(0, thumb ? 2 : 99) as f}
                  <div
                    class={"rounded border border-slate-200 dark:border-slate-700 bg-slate-50 dark:bg-slate-800/40 flex items-center text-slate-400 truncate " +
                      (thumb ? "h-2.5 px-0.5 text-[5px]" : "h-7 px-2 text-[10px]")}
                  >
                    {f.placeholder || f.caption || f.name}
                  </div>
                {/each}
              </div>
            {:else if node.type === "action"}
              {@const IconComp = iconFor(node.icon)}
              <div
                class={"rounded font-semibold flex items-center justify-center gap-0.5 " +
                  (thumb ? "h-3 text-[6px]" : "h-8 text-[11px] gap-1") +
                  " " +
                  (node.variant === "ink"
                    ? "bg-slate-900 text-white dark:bg-slate-100 dark:text-slate-900"
                    : node.variant === "primary"
                      ? "bg-indigo-600 text-white shadow-xs"
                      : "border border-slate-200 dark:border-slate-700 text-slate-700 dark:text-slate-200")}
              >
                {#if IconComp && node.iconPosition !== "end" && !thumb}<IconComp class="size-3.5" />{/if}
                <span class="truncate px-0.5">{node.caption}</span>
                {#if IconComp && node.iconPosition === "end" && !thumb}<IconComp class="size-3.5" />{/if}
              </div>
            {/if}
          {/each}
        {/if}
      </div>

      {#if preview.showFooter && preview.footerActions?.length}
        <div
          class={"border-t border-slate-100 dark:border-slate-800 flex flex-wrap justify-end " +
            (thumb ? "px-1 pb-1 pt-0.5 gap-0.5" : "px-5 pb-4 pt-2 gap-1.5")}
        >
          {#each preview.footerActions.slice(0, footerLimit) as a}
            <div
              class={"rounded font-semibold inline-flex items-center border truncate " +
                (thumb ? "h-3 px-1 text-[5px] gap-0" : "h-7 px-2.5 text-[10px] gap-1") +
                " " +
                (a.primary
                  ? "bg-indigo-600 text-white border-indigo-600"
                  : "bg-white dark:bg-slate-900 text-slate-700 dark:text-slate-200 border-slate-200 dark:border-slate-700")}
            >
              <span class="truncate">{a.caption}</span>
            </div>
          {/each}
        </div>
      {/if}
    </div>
    {#if !thumb}
      <p class="relative mt-2 text-center text-[10px] text-slate-400">
        Apply preview · {preview.pageType} · matches BOS source
      </p>
    {/if}
  </div>
  {/if}
{:else}
  <p class="text-xs text-slate-400">No preview available.</p>
{/if}
