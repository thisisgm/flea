use super::{bridge::Bridge, catalog, object, string, Options, ToolResult};
use crate::ipc::agent_wire::{self as rpc, Error, Fault, Id, Request};
use crate::jsondoc::{self, Json};
use std::io::{self, BufRead, Read, Write};

pub(super) const MAX_STDIN_LINE_BYTES: usize = 1024 * 1024;
const DEFAULT_PROTOCOL: &str = "2025-03-26";
const FIRST_PROTOCOL: &str = "2024-11-05";

// Sample input: {"jsonrpc":"2.0","id":1,"method":"ping"} followed by a newline.
pub(super) fn serve(
    mut input: impl BufRead,
    mut output: impl Write,
    options: Options,
) -> io::Result<()> {
    let mut bridge = Bridge::new(options);
    let mut line = Vec::new();
    loop {
        line.clear();
        let size = input
            .by_ref()
            .take((MAX_STDIN_LINE_BYTES + 1) as u64)
            .read_until(b'\n', &mut line)?;
        if size == 0 {
            return Ok(());
        }
        if size > MAX_STDIN_LINE_BYTES {
            emit_fault(&mut output, Fault::invalid("Request line is too long"))?;
            output.flush()?;
            if !line.ends_with(b"\n") {
                input.skip_until(b'\n')?;
            }
            continue;
        }
        match decode(&line) {
            Ok(Json::Arr(batch)) if !batch.is_empty() => {
                write_batch(batch, &mut bridge, &mut output)?
            }
            Ok(value) => {
                if let Some(reply) = respond(value, &mut bridge) {
                    output.write_all(reply.as_bytes())?;
                }
            }
            Err(fault) => emit_fault(&mut output, fault)?,
        }
        output.flush()?;
    }
}

// Sample input: b"{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n".
fn decode(line: &[u8]) -> Result<Json, Fault> {
    if !line.ends_with(b"\n") {
        return Err(Fault::parse());
    }
    let text = rpc::validate_text(line)?;
    jsondoc::parse(text).map_err(|_| Fault::parse())
}

fn emit_fault(output: &mut impl Write, fault: Fault) -> io::Result<()> {
    if let Some(id) = fault.id {
        output.write_all(rpc::encode_response(id, Err(fault.error)).as_bytes())?;
    }
    Ok(())
}

fn write_batch(batch: Vec<Json>, bridge: &mut Bridge, output: &mut impl Write) -> io::Result<()> {
    let mut started = false;
    for item in batch {
        if let Some(mut reply) = respond(item, bridge) {
            output.write_all(if started { b"," } else { b"[" })?;
            started = true;
            reply.pop();
            output.write_all(reply.as_bytes())?;
        }
    }
    if started {
        output.write_all(b"]\n")?;
    }
    Ok(())
}

fn respond(value: Json, bridge: &mut Bridge) -> Option<String> {
    if value.get("jsonrpc").and_then(Json::as_str) == Some(rpc::VERSION)
        && value
            .get("method")
            .and_then(Json::as_str)
            .is_some_and(|method| method.starts_with("notifications/"))
    {
        return None;
    }
    let request = match Request::from_json(value) {
        Ok(request) => request,
        Err(fault) => return Some(rpc::encode_response(fault.id?, Err(fault.error))),
    };
    let id: Id = request.id?;
    Some(rpc::encode_response(
        id,
        dispatch(&request.method, request.params, bridge),
    ))
}

fn dispatch(method: &str, params: Option<Json>, bridge: &mut Bridge) -> Result<Json, Error> {
    match method {
        "initialize" => initialize(params.as_ref()),
        "ping" | "tools/list" if matches!(params, Some(Json::Arr(_))) => {
            Err(Error::new(rpc::INVALID_PARAMS, "Params must be an object"))
        }
        "ping" => Ok(object([])),
        "tools/list" => Ok(catalog::list()),
        "tools/call" => {
            let (tool, arguments) = catalog::call(params)?;
            Ok(tool_result(bridge.call(tool, arguments)))
        }
        _ => Err(Error::new(rpc::METHOD_NOT_FOUND, "Method not found")),
    }
}

// Sample input: {"protocolVersion":"2024-11-05","capabilities":{},"clientInfo":{"name":"client","version":"1"}}
fn initialize(params: Option<&Json>) -> Result<Json, Error> {
    let requested = params
        .and_then(|value| value.get("protocolVersion"))
        .and_then(Json::as_str)
        .ok_or_else(|| Error::new(rpc::INVALID_PARAMS, "initialize needs protocolVersion"))?;
    let protocol = match requested {
        FIRST_PROTOCOL => FIRST_PROTOCOL,
        _ => DEFAULT_PROTOCOL,
    };
    Ok(object([
        ("protocolVersion", string(protocol)),
        ("capabilities", object([("tools", object([]))])),
        (
            "serverInfo",
            object([
                ("name", string("flea")),
                ("version", string(env!("CARGO_PKG_VERSION"))),
            ]),
        ),
    ]))
}

fn tool_result(result: ToolResult) -> Json {
    let failed = result.is_err();
    let value = result.unwrap_or_else(|error| error);
    let content = Json::Arr(vec![object([
        ("type", string("text")),
        ("text", string(jsondoc::render_compact(&value))),
    ])]);
    if failed {
        object([("content", content), ("isError", Json::Bool(true))])
    } else {
        object([("content", content)])
    }
}
