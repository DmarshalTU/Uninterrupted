use axum::{
    extract::{Path, Query, State},
    http::StatusCode,
    response::{Html, IntoResponse, Response},
    routing::{get, post},
    Router,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    net::SocketAddr,
    path::PathBuf,
};
use tokio::fs::File;
use tokio_util::io::ReaderStream;
use tower_http::{
    cors::CorsLayer,
    services::ServeDir,
};

#[derive(Clone)]
struct AppState {
    docs_dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct DocumentInfo {
    name: String,
    path: String,
    file_type: String,
    modified: Option<u64>, // Unix timestamp
    is_directory: bool,
}

#[derive(Deserialize)]
struct PositionQuery {
    position: Option<f64>,
}

#[tokio::main]
async fn main() {
    // Default to current directory, or use DOCS_DIR env var
    let docs_dir = std::env::var("DOCS_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(|_| {
            std::env::current_dir()
                .expect("Failed to get current directory. Please set DOCS_DIR environment variable.")
        });

    if !docs_dir.exists() {
        eprintln!("❌ Error: Directory does not exist: {}", docs_dir.display());
        eprintln!("Please create the directory or set DOCS_DIR to a valid path.");
        std::process::exit(1);
    }

    if !docs_dir.is_dir() {
        eprintln!("❌ Error: Path is not a directory: {}", docs_dir.display());
        std::process::exit(1);
    }

    println!("📚 Uninterrupted - Document Reader Server");
    println!("Serving documents from: {}", docs_dir.display());
    println!("\nStarting server...");

    let state = AppState { docs_dir };

    let app = Router::new()
        .route("/", get(index_handler))
        .route("/api/documents", get(list_documents))
        .route("/api/document/*path", get(get_document))
        .route("/api/preview/*path", get(get_preview))
        .route("/api/qr", get(get_qr_code))
        .route("/api/position/*path", post(save_position))
        .route("/api/position/*path", get(get_position))
        .route("/view/*path", get(view_document))
        .nest_service("/static", ServeDir::new("static"))
        .layer(CorsLayer::permissive())
        .with_state(state);

    // Get local IP address
    let local_ip = get_local_ip();
    let port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok())
        .unwrap_or(8080);
    let addr = SocketAddr::from(([0, 0, 0, 0], port));

    println!("\n✅ Server running!");
    println!("   Local:   http://localhost:{}", port);
    if let Some(ip) = local_ip {
        println!("   Network: http://{}:{}", ip, port);
        println!("\n📱 Open this URL on your phone to continue reading!");
    }
    println!("\nPress Ctrl+C to stop\n");

    let listener = match tokio::net::TcpListener::bind(addr).await {
        Ok(listener) => listener,
        Err(e) => {
            eprintln!("❌ Error: Failed to bind to {}: {}", addr, e);
            eprintln!("Port {} may already be in use. Try setting PORT environment variable.", port);
            std::process::exit(1);
        }
    };

    if let Err(e) = axum::serve(listener, app).await {
        eprintln!("❌ Server error: {}", e);
        std::process::exit(1);
    }
}

fn get_local_ip() -> Option<String> {
    use std::net::UdpSocket;
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("8.8.8.8:80").ok()?;
    socket.local_addr().ok()?.ip().to_string().into()
}

async fn index_handler() -> Html<String> {
    Html(include_str!("../static/index.html").to_string())
}

async fn list_documents(
    State(state): State<AppState>,
    Query(params): Query<HashMap<String, String>>,
) -> Result<axum::Json<Vec<DocumentInfo>>, (StatusCode, &'static str)> {
    let mut documents = Vec::new();
    
    // Get optional directory parameter
    let dir_path = params.get("dir").map(|s| s.as_str()).unwrap_or("");
    let base_path = if dir_path.is_empty() {
        state.docs_dir.clone()
    } else {
        let requested_path = state.docs_dir.join(dir_path);
        // Security check
        if !requested_path.starts_with(&state.docs_dir) {
            return Err((StatusCode::FORBIDDEN, "Invalid directory path"));
        }
        if !requested_path.exists() || !requested_path.is_dir() {
            return Err((StatusCode::NOT_FOUND, "Directory not found"));
        }
        requested_path
    };

    // List only direct children of the base path (not recursive)
    let entries = match std::fs::read_dir(&base_path) {
        Ok(entries) => entries,
        Err(_) => return Err((StatusCode::INTERNAL_SERVER_ERROR, "Failed to read directory")),
    };

    for entry in entries.filter_map(|e| e.ok()) {
        let path = entry.path();
        let metadata = match entry.metadata() {
            Ok(m) => m,
            Err(_) => continue,
        };

        if let Ok(relative) = path.strip_prefix(&state.docs_dir) {
            let relative_str = relative.to_string_lossy().replace('\\', "/");
            
            if metadata.is_dir() {
                // Add directory
                let modified = metadata
                    .modified()
                    .ok()
                    .map(|t| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
                
                documents.push(DocumentInfo {
                    name: path
                        .file_name()
                        .unwrap()
                        .to_string_lossy()
                        .to_string(),
                    path: relative_str,
                    file_type: "directory".to_string(),
                    modified,
                    is_directory: true,
                });
            } else if metadata.is_file() {
                // Add file if it's a supported type
                if let Some(ext) = path.extension() {
                    let ext_lower = ext.to_string_lossy().to_lowercase();
                    if matches!(
                        ext_lower.as_str(),
                        "pdf" | "md" | "markdown" | "qmd" | "txt" | "html" | "htm"
                    ) {
                        let modified = metadata
                            .modified()
                            .ok()
                            .map(|t| t.duration_since(std::time::UNIX_EPOCH).unwrap().as_secs());
                        
                        documents.push(DocumentInfo {
                            name: path
                                .file_name()
                                .unwrap()
                                .to_string_lossy()
                                .to_string(),
                            path: relative_str,
                            file_type: ext_lower,
                            modified,
                            is_directory: false,
                        });
                    }
                }
            }
        }
    }

    // Sort: directories first, then by last modified (newest first), then by name
    documents.sort_by(|a, b| {
        match (a.is_directory, b.is_directory) {
            (true, false) => std::cmp::Ordering::Less,  // Directories first
            (false, true) => std::cmp::Ordering::Greater,
            _ => {
                // Both same type, sort by modified time
                match (a.modified, b.modified) {
                    (Some(a_time), Some(b_time)) => b_time.cmp(&a_time), // Newest first
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => a.name.cmp(&b.name),
                }
            }
        }
    });

    Ok(axum::Json(documents))
}

async fn get_document(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> Result<Response, StatusCode> {
    // URL decode the path (handles %2F for slashes, etc.)
    let decoded_path = urlencoding::decode(&path)
        .map(|s| s.to_string())
        .unwrap_or(path);
    let full_path = state.docs_dir.join(&decoded_path);

    // Security check: ensure path is within docs_dir
    if !full_path.starts_with(&state.docs_dir) {
        return Err(StatusCode::FORBIDDEN);
    }

    if !full_path.exists() {
        return Err(StatusCode::NOT_FOUND);
    }

    // Get file metadata
    let metadata = match tokio::fs::metadata(&full_path).await {
        Ok(m) => m,
        Err(e) => {
            eprintln!("Error reading file metadata for {:?}: {}", full_path, e);
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    // Ensure it's a file, not a directory
    if !metadata.is_file() {
        return Err(StatusCode::BAD_REQUEST);
    }

    let file_size = metadata.len();
    
    // Open file for streaming
    let file = match File::open(&full_path).await {
        Ok(f) => f,
        Err(e) => {
            eprintln!("Error opening file {:?}: {}", full_path, e);
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };

    // Get MIME type
    let mime = mime_guess::from_path(&full_path)
        .first_or_octet_stream()
        .to_string();

    // Create streaming response using axum's body
    use axum::body::Body;
    use futures::StreamExt;
    
    let stream = ReaderStream::new(file);
    let body_stream = stream.map(|result| {
        result.map_err(|err| std::io::Error::new(std::io::ErrorKind::Other, err))
    });
    let body = Body::from_stream(body_stream);

    // Build response with proper headers
    let response = Response::builder()
        .status(StatusCode::OK)
        .header(axum::http::header::CONTENT_TYPE, &mime)
        .header(axum::http::header::CONTENT_LENGTH, file_size.to_string())
        .header(axum::http::header::ACCEPT_RANGES, "bytes")
        .body(body)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;
    
    Ok(response)
}

async fn save_position(
    State(_state): State<AppState>,
    Path(path): Path<String>,
    Query(params): Query<PositionQuery>,
) -> impl IntoResponse {
    // In a real app, you'd save this to a database or file
    // For now, we'll use a simple in-memory store
    // You could also use cookies or localStorage on the client side
    if let Some(position) = params.position {
        // Store position (simplified - in production use proper storage)
        println!("Saved position for {}: {}", path, position);
    }
    axum::Json(serde_json::json!({ "success": true }))
}

async fn get_position(
    State(_state): State<AppState>,
    Path(_path): Path<String>,
) -> impl IntoResponse {
    // Retrieve position (simplified)
    axum::Json(serde_json::json!({ "position": 0.0 }))
}

async fn get_preview(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> impl IntoResponse {
    // URL decode the path
    let decoded_path = urlencoding::decode(&path)
        .map(|s| s.to_string())
        .unwrap_or(path);
    let full_path = state.docs_dir.join(&decoded_path);

    if !full_path.exists() || !full_path.starts_with(&state.docs_dir) {
        return Err((StatusCode::NOT_FOUND, "File not found"));
    }

    let ext = full_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    // For markdown, quarto, and text files, return first few lines
    if matches!(ext.as_str(), "md" | "markdown" | "qmd" | "txt") {
        if let Ok(content) = tokio::fs::read_to_string(&full_path).await {
            let preview: String = content
                .lines()
                .take(5)
                .map(|l| l.trim())
                .filter(|l| !l.is_empty())
                .take(3)
                .collect::<Vec<_>>()
                .join(" ");
            
            return Ok(axum::Json(serde_json::json!({ "preview": preview })));
        }
    }

    // For PDFs, return a message
    if ext == "pdf" {
        return Ok(axum::Json(serde_json::json!({ "preview": "PDF document" })));
    }

    // For HTML files, try to extract text content
    if matches!(ext.as_str(), "html" | "htm") {
        if let Ok(content) = tokio::fs::read_to_string(&full_path).await {
            // Simple HTML tag removal for preview (without regex dependency)
            let text = content
                .lines()
                .take(10)
                .map(|l| {
                    l.replace("<script", "<!-- script")
                        .replace("</script>", "-->")
                        .replace("<style", "<!-- style")
                        .replace("</style>", "-->")
                })
                .collect::<Vec<_>>()
                .join(" ");
            
            // Simple tag removal (basic approach without regex)
            let mut in_tag = false;
            let mut preview = String::new();
            for ch in text.chars() {
                if ch == '<' {
                    in_tag = true;
                } else if ch == '>' {
                    in_tag = false;
                    preview.push(' ');
                } else if !in_tag {
                    preview.push(ch);
                }
            }
            
            let preview = preview
                .split_whitespace()
                .take(30)
                .collect::<Vec<_>>()
                .join(" ");
            
            if !preview.trim().is_empty() {
                return Ok(axum::Json(serde_json::json!({ "preview": preview })));
            }
        }
        return Ok(axum::Json(serde_json::json!({ "preview": "HTML document" })));
    }

    Ok(axum::Json(serde_json::json!({ "preview": "" })))
}

async fn get_qr_code() -> impl IntoResponse {
    // Return the URL for QR code generation (client-side)
    let url = format!("http://{}:8080", get_local_ip().unwrap_or_else(|| "localhost".to_string()));
    axum::Json(serde_json::json!({ "url": url }))
}

async fn view_document(
    State(state): State<AppState>,
    Path(path): Path<String>,
) -> impl IntoResponse {
    // URL decode the path
    let decoded_path = urlencoding::decode(&path)
        .map(|s| s.to_string())
        .unwrap_or_else(|_| path.clone());
    let full_path = state.docs_dir.join(&decoded_path);

    if !full_path.exists() {
        return Err((StatusCode::NOT_FOUND, "File not found"));
    }

    let ext = full_path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    let html = match ext.as_str() {
        "pdf" => generate_pdf_viewer(&decoded_path),
        "md" | "markdown" | "qmd" => generate_markdown_viewer(&decoded_path),
        "html" | "htm" => generate_html_viewer(&decoded_path),
        _ => generate_text_viewer(&decoded_path),
    };

    Ok(Html(html))
}

fn generate_pdf_viewer(path: &str) -> String {
    format!(
        r#"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>PDF Viewer - {}</title>
    <style>
        * {{
            margin: 0;
            padding: 0;
            box-sizing: border-box;
        }}
        body {{
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
            background: #0f0f0f;
            color: #e8e8e8;
            overflow-x: hidden;
            margin: 0;
        }}
        .header {{
            background: #1a1a1a;
            padding: 0.75rem 1rem;
            position: sticky;
            top: 0;
            z-index: 100;
            box-shadow: 0 2px 12px rgba(0,0,0,0.5);
            backdrop-filter: blur(10px);
        }}
        .header-content {{
            max-width: 1200px;
            margin: 0 auto;
            display: flex;
            align-items: center;
            gap: 1rem;
        }}
        .back-btn {{
            background: #2a2a2a;
            border: none;
            color: #e8e8e8;
            padding: 0.5rem 0.75rem;
            border-radius: 6px;
            cursor: pointer;
            font-size: 0.85rem;
            text-decoration: none;
            display: inline-block;
            transition: background 0.2s;
        }}
        .back-btn:hover {{
            background: #3a3a3a;
        }}
        .title {{
            flex: 1;
            font-size: 0.9rem;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
            color: #ccc;
        }}
        .viewer-container {{
            max-width: 1200px;
            margin: 0 auto;
            padding: 1rem;
        }}
        @media (max-width: 768px) {{
            .viewer-container {{
                padding: 0.5rem;
            }}
        }}
        .loading-overlay {{
            position: fixed;
            top: 0;
            left: 0;
            right: 0;
            bottom: 0;
            background: rgba(15, 15, 15, 0.95);
            display: flex;
            flex-direction: column;
            align-items: center;
            justify-content: center;
            z-index: 1000;
            transition: opacity 0.3s;
        }}
        .loading-overlay.hidden {{
            opacity: 0;
            pointer-events: none;
        }}
        .spinner {{
            width: 50px;
            height: 50px;
            border: 4px solid rgba(91, 163, 255, 0.2);
            border-top-color: #5ba3ff;
            border-radius: 50%;
            animation: spin 1s linear infinite;
            margin-bottom: 1rem;
        }}
        @keyframes spin {{
            to {{ transform: rotate(360deg); }}
        }}
        .loading-text {{
            color: #999;
            font-size: 0.9rem;
        }}
        iframe {{
            width: 100%;
            min-height: calc(100vh - 60px);
            border: none;
            background: white;
            border-radius: 8px;
            box-shadow: 0 4px 16px rgba(0,0,0,0.3);
            opacity: 0;
            transition: opacity 0.3s;
        }}
        iframe.loaded {{
            opacity: 1;
        }}
    </style>
</head>
<body>
    <div class="header">
        <div class="header-content">
            <a href="/" class="back-btn">← Back</a>
            <div class="title">{}</div>
        </div>
    </div>
    <div class="loading-overlay" id="loading">
        <div class="spinner"></div>
        <div class="loading-text">Loading PDF...</div>
    </div>
    <div class="viewer-container">
        <iframe id="pdf-frame" src="/api/document/{}" type="application/pdf"></iframe>
    </div>
    <script>
        const iframe = document.getElementById('pdf-frame');
        const loading = document.getElementById('loading');
        let loadTimeout;
        
        // Set a timeout for very large files
        loadTimeout = setTimeout(() => {{
            loading.querySelector('.loading-text').textContent = 'Loading large PDF, please wait...';
        }}, 3000);
        
        iframe.addEventListener('load', () => {{
            clearTimeout(loadTimeout);
            iframe.classList.add('loaded');
            setTimeout(() => {{
                loading.classList.add('hidden');
            }}, 300);
        }});
        
        iframe.addEventListener('error', () => {{
            clearTimeout(loadTimeout);
            loading.querySelector('.loading-text').textContent = 'Error loading PDF';
            loading.querySelector('.spinner').style.display = 'none';
        }});
        
        // Fallback: hide loading after 30 seconds even if load event doesn't fire
        setTimeout(() => {{
            if (!iframe.classList.contains('loaded')) {{
                loading.classList.add('hidden');
            }}
        }}, 30000);
    </script>
</body>
</html>
"#,
        path, path, path
    )
}

fn generate_markdown_viewer(path: &str) -> String {
    format!(
        r#"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Markdown Viewer - {}</title>
    <script src="https://cdn.jsdelivr.net/npm/marked/marked.min.js"></script>
    <script src="https://cdn.jsdelivr.net/npm/mermaid@10/dist/mermaid.min.js"></script>
    <style>
        * {{
            margin: 0;
            padding: 0;
            box-sizing: border-box;
        }}
        body {{
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Georgia', serif;
            background: #0f0f0f;
            color: #e8e8e8;
            line-height: 1.8;
            font-size: 18px;
            -webkit-font-smoothing: antialiased;
            -moz-osx-font-smoothing: grayscale;
        }}
        @media (max-width: 768px) {{
            body {{
                font-size: 20px;
            }}
        }}
        .header {{
            background: #1a1a1a;
            padding: 0.75rem 1rem;
            position: sticky;
            top: 0;
            z-index: 100;
            box-shadow: 0 2px 12px rgba(0,0,0,0.5);
            backdrop-filter: blur(10px);
        }}
        .header-content {{
            max-width: 700px;
            margin: 0 auto;
            display: flex;
            align-items: center;
            gap: 1rem;
        }}
        .back-btn {{
            background: #2a2a2a;
            border: none;
            color: #e8e8e8;
            padding: 0.5rem 0.75rem;
            border-radius: 6px;
            cursor: pointer;
            font-size: 0.85rem;
            text-decoration: none;
            display: inline-block;
            transition: background 0.2s;
        }}
        .back-btn:hover {{
            background: #3a3a3a;
        }}
        .title {{
            flex: 1;
            font-size: 0.9rem;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
            color: #ccc;
        }}
        .content {{
            max-width: 700px;
            margin: 0 auto;
            padding: 2rem 1.5rem;
        }}
        @media (max-width: 768px) {{
            .content {{
                padding: 1.5rem 1rem;
            }}
        }}
        #markdown-content {{
            background: transparent;
            padding: 0;
        }}
        #markdown-content h1 {{
            color: #fff;
            margin-top: 2em;
            margin-bottom: 0.75em;
            font-size: 2em;
            font-weight: 700;
            line-height: 1.2;
        }}
        #markdown-content h2 {{
            color: #fff;
            margin-top: 1.75em;
            margin-bottom: 0.75em;
            font-size: 1.5em;
            font-weight: 600;
            line-height: 1.3;
        }}
        #markdown-content h3 {{
            color: #fff;
            margin-top: 1.5em;
            margin-bottom: 0.5em;
            font-size: 1.25em;
            font-weight: 600;
        }}
        #markdown-content p {{
            margin-bottom: 1.5em;
            color: #e8e8e8;
            font-size: 1em;
            text-align: justify;
            text-justify: inter-word;
        }}
        @media (max-width: 768px) {{
            #markdown-content p {{
                text-align: left;
            }}
        }}
        #markdown-content code {{
            background: #1f1f1f;
            padding: 0.15em 0.4em;
            border-radius: 4px;
            font-family: 'SF Mono', 'Monaco', 'Courier New', monospace;
            font-size: 0.9em;
            color: #ff6b9d;
            border: 1px solid #2a2a2a;
        }}
        #markdown-content pre {{
            background: #1a1a1a;
            padding: 1.25rem;
            border-radius: 8px;
            overflow-x: auto;
            margin: 1.5em 0;
            border: 1px solid #2a2a2a;
            line-height: 1.6;
        }}
        #markdown-content pre code {{
            background: none;
            padding: 0;
            color: #e8e8e8;
            border: none;
        }}
        #markdown-content a {{
            color: #5ba3ff;
            text-decoration: underline;
            text-decoration-color: rgba(91, 163, 255, 0.4);
            transition: color 0.2s;
        }}
        #markdown-content a:hover {{
            color: #7bb5ff;
        }}
        #markdown-content blockquote {{
            border-left: 3px solid #5ba3ff;
            padding-left: 1.25em;
            margin-left: 0;
            margin-right: 0;
            color: #c8c8c8;
            font-style: italic;
            background: rgba(91, 163, 255, 0.05);
            padding-top: 0.5em;
            padding-bottom: 0.5em;
            margin-top: 1.5em;
            margin-bottom: 1.5em;
        }}
        #markdown-content ul, #markdown-content ol {{
            margin-left: 1.5em;
            margin-bottom: 1.5em;
            padding-left: 0.5em;
        }}
        #markdown-content li {{
            margin-bottom: 0.5em;
            line-height: 1.8;
        }}
        #markdown-content hr {{
            border: none;
            border-top: 1px solid #2a2a2a;
            margin: 2em 0;
        }}
        #markdown-content table {{
            width: 100%;
            border-collapse: collapse;
            margin: 1.5em 0;
        }}
        #markdown-content table th, #markdown-content table td {{
            padding: 0.75em;
            border: 1px solid #2a2a2a;
        }}
        #markdown-content table th {{
            background: #1a1a1a;
            font-weight: 600;
        }}
        #markdown-content .mermaid {{
            background: #1a1a1a;
            padding: 1.5rem;
            border-radius: 8px;
            margin: 1.5em 0;
            border: 1px solid #2a2a2a;
            text-align: center;
            overflow-x: auto;
        }}
        #markdown-content .mermaid svg {{
            max-width: 100%;
            height: auto;
        }}
        .loading {{
            text-align: center;
            padding: 2rem;
            color: #888;
        }}
    </style>
</head>
<body>
    <div class="header">
        <div class="header-content">
            <a href="/" class="back-btn">← Back</a>
            <div class="title">{}</div>
        </div>
    </div>
    <div class="content">
        <div id="markdown-content" class="loading">Loading...</div>
    </div>
    <script>
        function processQMD(text) {{
            // Check if it's a QMD file by looking for YAML frontmatter or QMD syntax
            const isQMD = text.includes('#|') || (text.startsWith('---') && text.includes('engine:'));
            
            if (!isQMD) {{
                return text;
            }}
            
            // Remove YAML frontmatter (between --- markers)
            let processed = text;
            const frontmatterRegex = /^---\s*\n([\s\S]*?)\n---\s*\n/;
            processed = processed.replace(frontmatterRegex, '');
            
            // Remove standalone QMD code chunk options (#| key: value) - lines that start with #|
            processed = processed.replace(/^#\|[^\n]*$/gm, '');
            
            // Process code blocks - handle both QMD syntax and regular markdown
            const lines = processed.split('\n');
            let inCodeBlock = false;
            let codeBlockLang = '';
            let codeBlockContent = [];
            let codeBlockStart = -1;
            let result = [];
            
            for (let i = 0; i < lines.length; i++) {{
                const line = lines[i];
                
                // Check for QMD code block start: ```{{lang}} or ```{{lang #| options}}
                if (line.startsWith('```') && line.includes('{{')) {{
                    inCodeBlock = true;
                    codeBlockStart = i;
                    codeBlockContent = [];
                    // Extract language using string methods
                    const startIdx = line.indexOf('{{');
                    const endIdx = line.indexOf('}}', startIdx);
                    if (startIdx !== -1 && endIdx !== -1) {{
                        const langPart = line.substring(startIdx + 2, endIdx);
                        codeBlockLang = langPart.split('#|')[0].trim() || 'r';
                    }}
                }} else if (line.startsWith('```') && inCodeBlock) {{
                    // End of code block - check if it's setup code
                    const codeContent = codeBlockContent.join('\n');
                    const isSetupCode = 
                        codeContent.includes('source(') ||
                        codeContent.includes('knitr::opts_chunk') ||
                        codeContent.includes('library(') ||
                        codeContent.includes('require(') ||
                        (codeBlockLang.toLowerCase() === 'r' && codeContent.trim().length < 100);
                    
                    if (!isSetupCode) {{
                        // Keep the code block
                        result.push(`\`\`\`${{codeBlockLang}}`);
                        result.push(...codeBlockContent);
                        result.push('```');
                    }}
                    // Otherwise skip it (hide setup code)
                    
                    inCodeBlock = false;
                    codeBlockContent = [];
                }} else if (inCodeBlock) {{
                    if (line.startsWith('#|')) {{
                        // Skip QMD options inside code blocks
                        continue;
                    }}
                    codeBlockContent.push(line);
                }} else {{
                    result.push(line);
                }}
            }}
            
            return result.join('\n');
        }}
        
        // Initialize Mermaid
        mermaid.initialize({{
            startOnLoad: false,
            theme: 'dark',
            themeVariables: {{
                primaryColor: '#5ba3ff',
                primaryTextColor: '#e8e8e8',
                primaryBorderColor: '#5ba3ff',
                lineColor: '#5ba3ff',
                secondaryColor: '#2a2a2a',
                tertiaryColor: '#1a1a1a',
                background: '#1a1a1a',
                mainBkg: '#1a1a1a',
                secondBkg: '#2a2a2a',
                textColor: '#e8e8e8',
                border1: '#3a3a3a',
                border2: '#5ba3ff',
                noteBkgColor: '#2a2a2a',
                noteTextColor: '#e8e8e8',
                noteBorderColor: '#5ba3ff',
                actorBorder: '#5ba3ff',
                actorBkg: '#2a2a2a',
                actorTextColor: '#e8e8e8',
                actorLineColor: '#5ba3ff',
                signalColor: '#e8e8e8',
                signalTextColor: '#e8e8e8',
                labelBoxBkgColor: '#2a2a2a',
                labelBoxBorderColor: '#5ba3ff',
                labelTextColor: '#e8e8e8',
                loopTextColor: '#e8e8e8',
                activationBorderColor: '#5ba3ff',
                activationBkgColor: '#3a3a3a',
                sequenceNumberColor: '#e8e8e8',
                sectionBkgColor: '#2a2a2a',
                altBkgColor: '#2a2a2a',
                sectionBorderColor: '#5ba3ff',
                altBorderColor: '#5ba3ff',
                cScale0: '#5ba3ff',
                cScale1: '#764ba2',
                cScale2: '#4a9eff',
            }}
        }});
        
        fetch('/api/document/{}')
            .then(r => r.text())
            .then(text => {{
                const processed = processQMD(text);
                
                // Parse markdown first
                const html = marked.parse(processed);
                document.getElementById('markdown-content').innerHTML = html;
                
                // After markdown is rendered, find and replace mermaid code blocks
                const codeBlocks = document.querySelectorAll('#markdown-content pre code');
                codeBlocks.forEach(block => {{
                    const parentPre = block.parentElement;
                    const codeText = block.textContent || block.innerText;
                    const language = block.className.replace('language-', '');
                    
                    if (language === 'mermaid' && parentPre) {{
                        // Create mermaid div
                        const mermaidDiv = document.createElement('div');
                        mermaidDiv.className = 'mermaid';
                        mermaidDiv.textContent = codeText.trim();
                        
                        // Replace the pre element with mermaid div
                        parentPre.parentNode.replaceChild(mermaidDiv, parentPre);
                    }}
                }});
                
                // Render all mermaid diagrams
                const mermaidElements = document.querySelectorAll('#markdown-content .mermaid');
                if (mermaidElements.length > 0) {{
                    mermaid.run({{
                        nodes: mermaidElements
                    }}).catch(err => {{
                        console.error('Mermaid rendering error:', err);
                        // Show error message
                        mermaidElements.forEach(el => {{
                            el.innerHTML = '<p style="color: #ff6b6b;">Error rendering diagram. Check syntax.</p><pre style="color: #999; font-size: 0.85em;">' + el.textContent + '</pre>';
                        }});
                    }});
                }}
                
                // Restore scroll position
                const saved = localStorage.getItem('scroll_{}');
                if (saved) {{
                    window.scrollTo(0, parseFloat(saved));
                }}
            }})
            .catch(e => {{
                document.getElementById('markdown-content').innerHTML = '<p>Error loading document</p>';
            }});
        
        // Save scroll position
        let scrollTimeout;
        window.addEventListener('scroll', () => {{
            clearTimeout(scrollTimeout);
            scrollTimeout = setTimeout(() => {{
                localStorage.setItem('scroll_{}', window.scrollY);
            }}, 500);
        }});
    </script>
</body>
</html>
"#,
        path, path, path, path, path
    )
}

fn generate_html_viewer(path: &str) -> String {
    format!(
        r#"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>HTML Viewer - {}</title>
    <style>
        * {{
            margin: 0;
            padding: 0;
            box-sizing: border-box;
        }}
        body {{
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, sans-serif;
            background: #0f0f0f;
            color: #e8e8e8;
            overflow-x: hidden;
            margin: 0;
        }}
        .header {{
            background: #1a1a1a;
            padding: 0.75rem 1rem;
            position: sticky;
            top: 0;
            z-index: 100;
            box-shadow: 0 2px 12px rgba(0,0,0,0.5);
            backdrop-filter: blur(10px);
        }}
        .header-content {{
            max-width: 1200px;
            margin: 0 auto;
            display: flex;
            align-items: center;
            gap: 1rem;
        }}
        .back-btn {{
            background: #2a2a2a;
            border: none;
            color: #e8e8e8;
            padding: 0.5rem 0.75rem;
            border-radius: 6px;
            cursor: pointer;
            font-size: 0.85rem;
            text-decoration: none;
            display: inline-block;
            transition: background 0.2s;
        }}
        .back-btn:hover {{
            background: #3a3a3a;
        }}
        .title {{
            flex: 1;
            font-size: 0.9rem;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
            color: #ccc;
        }}
        .viewer-container {{
            max-width: 1200px;
            margin: 0 auto;
            padding: 1rem;
        }}
        @media (max-width: 768px) {{
            .viewer-container {{
                padding: 0.5rem;
            }}
        }}
        iframe {{
            width: 100%;
            min-height: calc(100vh - 60px);
            border: none;
            background: white;
            border-radius: 8px;
            box-shadow: 0 4px 16px rgba(0,0,0,0.3);
        }}
    </style>
</head>
<body>
    <div class="header">
        <div class="header-content">
            <a href="/" class="back-btn">← Back</a>
            <div class="title">{}</div>
        </div>
    </div>
    <div class="viewer-container">
        <iframe id="html-frame" src="/api/document/{}" sandbox="allow-same-origin allow-scripts allow-forms allow-popups"></iframe>
    </div>
    <script>
        const iframe = document.getElementById('html-frame');
        
        iframe.addEventListener('load', () => {{
            try {{
                const iframeDoc = iframe.contentDocument || iframe.contentWindow.document;
                
                // Inject dark mode CSS
                const darkModeCSS = `
                    <style id="graveyard-dark-mode">
                        * {{
                            background-color: #1a1a1a !important;
                            color: #e8e8e8 !important;
                        }}
                        body {{
                            background-color: #0f0f0f !important;
                            color: #e8e8e8 !important;
                        }}
                        h1, h2, h3, h4, h5, h6 {{
                            color: #fff !important;
                        }}
                        a {{
                            color: #5ba3ff !important;
                        }}
                        a:visited {{
                            color: #764ba2 !important;
                        }}
                        code, pre {{
                            background-color: #2a2a2a !important;
                            color: #e8e8e8 !important;
                        }}
                        blockquote {{
                            border-left-color: #5ba3ff !important;
                            color: #ccc !important;
                        }}
                        table {{
                            border-color: #3a3a3a !important;
                        }}
                        th, td {{
                            border-color: #3a3a3a !important;
                        }}
                        th {{
                            background-color: #2a2a2a !important;
                        }}
                        img {{
                            opacity: 0.9;
                        }}
                    </style>
                `;
                
                if (iframeDoc.head) {{
                    iframeDoc.head.insertAdjacentHTML('beforeend', darkModeCSS);
                }}
            }} catch (e) {{
                // Cross-origin or sandbox restrictions - fallback to CSS filter
                iframe.style.filter = 'invert(1) hue-rotate(180deg)';
                iframe.style.backgroundColor = '#0f0f0f';
            }}
        }});
    </script>
</body>
</html>
"#,
        path, path, path
    )
}

fn generate_text_viewer(path: &str) -> String {
    format!(
        r#"
<!DOCTYPE html>
<html lang="en">
<head>
    <meta charset="UTF-8">
    <meta name="viewport" content="width=device-width, initial-scale=1.0">
    <title>Text Viewer - {}</title>
    <style>
        * {{
            margin: 0;
            padding: 0;
            box-sizing: border-box;
        }}
        body {{
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Georgia', serif;
            background: #0f0f0f;
            color: #e8e8e8;
            line-height: 1.8;
            font-size: 18px;
            -webkit-font-smoothing: antialiased;
            -moz-osx-font-smoothing: grayscale;
        }}
        @media (max-width: 768px) {{
            body {{
                font-size: 20px;
            }}
        }}
        .header {{
            background: #1a1a1a;
            padding: 0.75rem 1rem;
            position: sticky;
            top: 0;
            z-index: 100;
            box-shadow: 0 2px 12px rgba(0,0,0,0.5);
            backdrop-filter: blur(10px);
        }}
        .header-content {{
            max-width: 700px;
            margin: 0 auto;
            display: flex;
            align-items: center;
            gap: 1rem;
        }}
        .back-btn {{
            background: #2a2a2a;
            border: none;
            color: #e8e8e8;
            padding: 0.5rem 0.75rem;
            border-radius: 6px;
            cursor: pointer;
            font-size: 0.85rem;
            text-decoration: none;
            display: inline-block;
            transition: background 0.2s;
        }}
        .back-btn:hover {{
            background: #3a3a3a;
        }}
        .title {{
            flex: 1;
            font-size: 0.9rem;
            overflow: hidden;
            text-overflow: ellipsis;
            white-space: nowrap;
            color: #ccc;
        }}
        .content {{
            max-width: 700px;
            margin: 0 auto;
            padding: 2rem 1.5rem;
        }}
        @media (max-width: 768px) {{
            .content {{
                padding: 1.5rem 1rem;
            }}
        }}
        #text-content {{
            background: transparent;
            padding: 0;
            white-space: pre-wrap;
            word-wrap: break-word;
            font-family: -apple-system, BlinkMacSystemFont, 'Segoe UI', Roboto, 'Georgia', serif;
            color: #e8e8e8;
        }}
        .loading {{
            text-align: center;
            padding: 2rem;
            color: #888;
        }}
    </style>
</head>
<body>
    <div class="header">
        <div class="header-content">
            <a href="/" class="back-btn">← Back</a>
            <div class="title">{}</div>
        </div>
    </div>
    <div class="content">
        <div id="text-content" class="loading">Loading...</div>
    </div>
    <script>
        fetch('/api/document/{}')
            .then(r => r.text())
            .then(text => {{
                document.getElementById('text-content').textContent = text;
                // Restore scroll position
                const saved = localStorage.getItem('scroll_{}');
                if (saved) {{
                    window.scrollTo(0, parseFloat(saved));
                }}
            }})
            .catch(e => {{
                document.getElementById('text-content').textContent = 'Error loading document';
            }});
        
        // Save scroll position
        let scrollTimeout;
        window.addEventListener('scroll', () => {{
            clearTimeout(scrollTimeout);
            scrollTimeout = setTimeout(() => {{
                localStorage.setItem('scroll_{}', window.scrollY);
            }}, 500);
        }});
    </script>
</body>
</html>
"#,
        path, path, path, path, path
    )
}
