# 📚 Uninterrupted - Document Reader

A lightweight Rust web server that lets you continue reading your documents on any device when connected to the same network. Perfect for when you want to step away from your PC but keep reading!

## Features

- 📄 **PDF Support** - View PDFs directly in your browser
- 📝 **Markdown Support** - Rendered markdown with syntax highlighting
- 📱 **Mobile-Friendly** - Optimized UI for phone reading
- 🔍 **Search** - Quickly find documents
- 💾 **Position Tracking** - Remembers your scroll position
- 🌐 **Network Access** - Access from any device on the same WiFi/hotspot

## Quick Start

1. **Build the project:**
   ```bash
   cargo build --release
   ```

2. **Run the server:**
   ```bash
   cargo run --release
   ```
   
   Or specify a custom directory:
   ```bash
   DOCS_DIR=/path/to/your/documents cargo run --release
   ```

3. **Access from your devices:**
   - The server will print the local network URL when it starts
   - Open that URL on your phone's browser
   - Or use `http://localhost:8080` on the same PC

## Usage

1. Place your documents (PDF, Markdown, TXT, HTML) in the directory you're running from (or set `DOCS_DIR`)
2. Start the server
3. Open the URL on your phone
4. Browse and click on any document to start reading
5. Your scroll position is automatically saved!

## Supported File Types

- PDF (`.pdf`)
- Markdown (`.md`, `.markdown`, `.qmd`)
- Text files (`.txt`)
- HTML (`.html`, `.htm`)

## Configuration

- **Default directory**: Current working directory
- **Custom directory**: Set `DOCS_DIR` environment variable
- **Port**: Default is `8080`, set `PORT` environment variable to change

## Building

```bash
# Development
cargo build

# Release (optimized)
cargo build --release

# Run
cargo run --release
```

## How It Works

- The server scans the documents directory recursively
- Documents are served via a REST API
- The web UI provides a mobile-optimized reading experience
- Scroll positions are saved in browser localStorage
- PDFs are displayed using the browser's native PDF viewer
- Markdown is rendered client-side using the `marked` library

## Tips

- Make sure your PC and phone are on the same WiFi network
- If using a hotspot, connect both devices to it
- The server will show your local IP address when it starts
- Use the search box to quickly find documents
- Scroll position is saved automatically every 500ms

## License

MIT License - see [LICENSE](LICENSE) file for details.

## Contributing

Contributions are welcome! Feel free to open issues or submit pull requests.

## Author

DmarshalTU




