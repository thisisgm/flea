//! Windows MCP bridge stub (Obuntu for Windows ships its own 19-tool `obuntu-win mcp` server).
pub fn run(_arguments: &[String]) -> i32 {
    eprintln!("flea mcp: use `obuntu-win mcp` on Windows");
    1
}
