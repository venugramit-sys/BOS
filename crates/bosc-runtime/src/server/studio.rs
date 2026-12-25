use super::*;

pub(super) async fn dev_studio_handler(
    headers: HeaderMap,
    Extension(engine): Extension<Arc<BosEngine>>,
    Extension(node_config): Extension<Arc<NodeConfig>>,
) -> Response {
    if let Ok(ctx) = crate::auth_guard::resolve_session(&engine, &headers).await {
        let is_allowed = ctx.roles.iter().any(|r| {
            let u = r.to_uppercase();
            u == "DEVSTUDIO"
                || u == "SUPER"
                || u == "ADMIN"
                || u == "GLOBAL ADMIN"
                || u == "DEVELOPER"
        });
        if !is_allowed {
            let error_html = r#"<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>Access Restricted • BOS Enterprise</title>
  <style>
    *, *::before, *::after { box-sizing: border-box; margin: 0; padding: 0; }
    body {
      font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", Roboto, "Helvetica Neue", Arial, sans-serif;
      background: #f8fafc;
      color: #0f172a;
      display: flex;
      align-items: center;
      justify-content: center;
      min-height: 100vh;
      padding: 1.5rem;
    }
    @media (prefers-color-scheme: dark) {
      body { background: #020617; color: #f8fafc; }
      .card { background: #0f172a !important; border-color: #1e293b !important; }
      .text-muted { color: #94a3b8 !important; }
      .icon-box { background: rgba(239, 68, 68, 0.15) !important; color: #f87171 !important; border-color: rgba(239, 68, 68, 0.3) !important; }
      .btn-secondary { background: #1e293b !important; color: #f8fafc !important; border-color: #334155 !important; }
      .btn-secondary:hover { background: #334155 !important; }
    }
    .card {
      background: #ffffff;
      border: 1px solid #e2e8f0;
      border-radius: 1.25rem;
      box-shadow: 0 20px 25px -5px rgba(0, 0, 0, 0.05), 0 8px 10px -6px rgba(0, 0, 0, 0.03);
      max-width: 480px;
      width: 100%;
      padding: 2.5rem 2rem;
      text-align: center;
    }
    .icon-box {
      width: 60px;
      height: 60px;
      border-radius: 16px;
      background: #fef2f2;
      color: #ef4444;
      border: 1px solid #fee2e2;
      display: inline-flex;
      align-items: center;
      justify-content: center;
      margin-bottom: 1.25rem;
    }
    h1 {
      font-size: 1.25rem;
      font-weight: 700;
      letter-spacing: -0.025em;
      margin-bottom: 0.5rem;
    }
    .message {
      font-size: 0.9375rem;
      font-weight: 600;
      color: #dc2626;
      background: #fef2f2;
      border: 1px solid #fee2e2;
      border-radius: 10px;
      padding: 0.875rem 1rem;
      margin: 1.25rem 0;
      line-height: 1.45;
    }
    @media (prefers-color-scheme: dark) {
      .message {
        background: rgba(239, 68, 68, 0.1);
        border-color: rgba(239, 68, 68, 0.2);
        color: #fca5a5;
      }
    }
    .text-muted {
      color: #64748b;
      font-size: 0.8125rem;
      line-height: 1.5;
      margin-bottom: 1.75rem;
    }
    .actions {
      display: flex;
      flex-direction: column;
      gap: 0.75rem;
    }
    .btn {
      display: inline-flex;
      align-items: center;
      justify-content: center;
      gap: 0.5rem;
      font-size: 0.875rem;
      font-weight: 600;
      padding: 0.75rem 1.25rem;
      border-radius: 0.625rem;
      text-decoration: none;
      cursor: pointer;
      transition: all 0.15s ease-in-out;
      border: 1px solid transparent;
    }
    .btn-primary {
      background: #4f46e5;
      color: #ffffff;
    }
    .btn-primary:hover {
      background: #4338ca;
    }
    .btn-secondary {
      background: #f1f5f9;
      color: #334155;
      border-color: #e2e8f0;
    }
    .btn-secondary:hover {
      background: #e2e8f0;
    }
  </style>
</head>
<body>
  <div class="card">
    <div class="icon-box">
      <svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M12 22s8-4 8-10V5l-8-3-8 3v7c0 6 8 10 8 10"/>
        <path d="m9 12 2 2 4-4"/>
      </svg>
    </div>
    <h1>Access Restricted</h1>
    <div class="message">
      You do not have permissions to access this functionality.
    </div>
    <p class="text-muted">
      Developer Studio requires elevated administrative privileges (SUPER, Admin, Developer, or DevStudio role). Please contact your system administrator to assign development permissions.
    </p>
    <div class="actions">
      <button type="button" onclick="if (window.history.length > 1) { window.history.back(); } else { window.location.href = '/'; }" class="btn btn-primary">
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <path d="m12 19-7-7 7-7"/>
          <path d="M19 12H5"/>
        </svg>
        Return Back
      </button>
      <a href="/" class="btn btn-secondary">
        Return to Workspace
      </a>
    </div>
  </div>
</body>
</html>"#;
            return (
                StatusCode::FORBIDDEN,
                [("content-type", "text/html; charset=utf-8")],
                error_html,
            )
                .into_response();
        }
    }

    let static_dir = std::path::Path::new(&node_config.ui.static_dir);
    let candidates = [
        static_dir.join("dev-studio.html"),
        std::path::PathBuf::from("ui/dist/dev-studio.html"),
        std::path::PathBuf::from("../../ui/dist/dev-studio.html"),
    ];

    for path in &candidates {
        if path.is_file() {
            if let Ok(file_content) = std::fs::read_to_string(path) {
                return (
                    StatusCode::OK,
                    [("content-type", "text/html; charset=utf-8")],
                    file_content,
                )
                    .into_response();
            }
        }
    }

    (
        StatusCode::OK,
        [("content-type", "text/html; charset=utf-8")],
        r#"<!DOCTYPE html><html><head><title>Developer Studio</title></head><body><div id="app"></div><script type="module" src="/src/studio/main.js"></script></body></html>"#,
    )
        .into_response()
}

pub(super) async fn api_studio_handler(
    Extension(node_config): Extension<Arc<NodeConfig>>,
) -> Response {
    let static_dir = std::path::Path::new(&node_config.ui.static_dir);
    let candidates = [
        static_dir.join("api-studio.html"),
        std::path::PathBuf::from("ui/dist/api-studio.html"),
        std::path::PathBuf::from("../../ui/dist/api-studio.html"),
    ];
    for path in &candidates {
        if path.is_file() {
            if let Ok(c) = std::fs::read_to_string(path) {
                return (
                    StatusCode::OK,
                    [("content-type", "text/html; charset=utf-8")],
                    c,
                )
                    .into_response();
            }
        }
    }
    (StatusCode::OK, [("content-type", "text/html; charset=utf-8")], "<!DOCTYPE html><html><body>API Studio</body></html>").into_response()
}

pub(super) async fn showcase_handler(
    Extension(node_config): Extension<Arc<NodeConfig>>,
) -> Response {
    let static_dir = std::path::Path::new(&node_config.ui.static_dir);
    let candidates = [
        static_dir.join("showcase.html"),
        std::path::PathBuf::from("ui/dist/showcase.html"),
        std::path::PathBuf::from("../../ui/dist/showcase.html"),
    ];
    for path in &candidates {
        if path.is_file() {
            if let Ok(c) = std::fs::read_to_string(path) {
                return (
                    StatusCode::OK,
                    [("content-type", "text/html; charset=utf-8")],
                    c,
                )
                    .into_response();
            }
        }
    }
    (StatusCode::OK, [("content-type", "text/html; charset=utf-8")], "<!DOCTYPE html><html><body>Showcase</body></html>").into_response()
}

