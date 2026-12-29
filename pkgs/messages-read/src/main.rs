use messages_read::beeper::{self, ChatsReq, SearchReq};
use messages_read::imessage::{self, ImsgChatsReq, ImsgHistoryReq};
use serde_json::json;
use std::io::{self, Read};
use std::path::PathBuf;
use std::process::ExitCode;

fn read_stdin() -> Result<String, String> {
    let mut buf = String::new();
    io::stdin()
        .read_to_string(&mut buf)
        .map_err(|e| format!("read stdin: {e}"))?;
    if buf.trim().is_empty() {
        Ok("{}".to_string())
    } else {
        Ok(buf)
    }
}

fn beeper_root() -> PathBuf {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    home.join(".hermes/calendar-review")
}

fn main() -> ExitCode {
    let subcmd = std::env::args().nth(1).unwrap_or_default();
    let res = read_stdin().and_then(|raw| match subcmd.as_str() {
        "beeper_chats" => {
            let req: ChatsReq = serde_json::from_str(&raw).map_err(|e| format!("bad args: {e}"))?;
            let chats = beeper::list_chats(&beeper_root(), &req)?;
            Ok(json!({ "chats": chats, "count": chats.len() }))
        }
        "beeper_search" => {
            let req: SearchReq = serde_json::from_str(&raw).map_err(|e| format!("bad args: {e}"))?;
            let messages = beeper::search_messages(&beeper_root(), &req)?;
            Ok(json!({ "messages": messages, "count": messages.len() }))
        }
        "imessage_chats" => {
            let req: ImsgChatsReq =
                serde_json::from_str(&raw).map_err(|e| format!("bad args: {e}"))?;
            let chats = imessage::list_chats(&req)?;
            Ok(json!({ "chats": chats, "count": chats.len() }))
        }
        "imessage_history" => {
            let req: ImsgHistoryReq =
                serde_json::from_str(&raw).map_err(|e| format!("bad args: {e}"))?;
            let messages = imessage::chat_history(&req)?;
            Ok(json!({ "messages": messages, "count": messages.len() }))
        }
        _ => Err("usage: messages-read <beeper_chats|beeper_search|imessage_chats|imessage_history>".to_string()),
    });

    match res {
        Ok(val) => {
            println!("{val}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            println!("{}", json!({ "error": err }));
            ExitCode::from(1)
        }
    }
}
