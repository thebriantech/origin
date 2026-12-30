# Read-only MCP server

Build the CLI and point a trusted local client at the executable. The server speaks [MCP over stdio](https://modelcontextprotocol.io/specification/2025-06-18/basic/transports) with protocol revision `2025-06-18`. For a Windows desktop library, substitute the absolute path to the catalog in the example.

```json
{"mcpServers":{"origin":{"command":"C:/Origin/origin-cli.exe","args":["mcp","--db","C:/Users/USER/AppData/Local/Origin/desktop.sqlite3","--model-dir","C:/Origin/siglip2"],"env":{"ORT_DYLIB_PATH":"C:/Origin/onnxruntime.dll"}}}}
```

- `library_status` returns counts and availability for up to 100 sources.
- `search_media` accepts a query such as `kind:audio ext:wav bell`.
- `search_words` returns recognized text and timestamps. Prefix with `~` to rank by meaning using the [optional multilingual pack](DESKTOP.md#import-options). `search_sounds` ranks semantic audio windows with a local CLAP pack under `ORIGIN_CLAP_DIR` or next to the SigLIP directory.
- `search_scenes` takes a description and needs the local model. Rankings are raw cosine scores.
- `search_similar` uses a stored vector for an asset ID and optional sample ID.
- `get_media_metadata`, `get_video_segments` and `get_preview` accept catalog IDs. Use `after_ms` to continue listing video samples.

Search and segment limits default to ten and are capped at 25. The server has no filesystem path argument in its tool schemas and no write tools. Results may include private relative paths, metadata and cached JPEGs. A remote model connected by your client may receive this content. Only attach libraries you intend to expose.
