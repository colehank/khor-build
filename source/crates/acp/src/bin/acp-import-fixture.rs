//! Closed stdio fixture for real catalog/fork wire tests. No model or files
//! outside the caller's explicit private fixture directory are accessed.
use serde_json::{json, Value};
use std::io::{BufRead, Write};

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let mode = args.get(1).map(String::as_str).unwrap_or("full");
    let directory = args
        .get(2)
        .map(std::path::PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    for line in std::io::stdin().lock().lines() {
        let request: Value = serde_json::from_str(&line.unwrap()).unwrap();
        let method = request["method"].as_str().unwrap_or("");
        if method == "notifications/initialized" {
            continue;
        }
        let mut log = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(directory.join("methods.jsonl"))
            .unwrap();
        writeln!(log, "{}", request).unwrap();
        let result = match method {
            "initialize" if mode == "missing-adapter" => return,
            "initialize" if mode == "catalog-login" => {
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0","id":request["id"],
                    "error":{"code":-32000,"message":"Sign in before discovering sessions"}})
                );
                std::io::stdout().flush().unwrap();
                continue;
            }
            "session/list" if mode == "catalog-disconnect" => return,
            "initialize" => {
                let mut caps =
                    json!({"loadSession":true,"sessionCapabilities":{"list":{},"resume":{}}});
                if mode == "recovery-resume" {
                    caps["loadSession"] = json!(false);
                }
                if mode != "no-archive" {
                    caps["sessionCapabilities"]["archive"] = json!({});
                }
                if mode != "no-fork" {
                    caps["sessionCapabilities"]["fork"] = json!({});
                }
                if mode == "config-load" || mode == "recovery-load" {
                    caps["sessionCapabilities"]
                        .as_object_mut()
                        .unwrap()
                        .remove("resume");
                }
                match mode {
                    "create-only" => caps = json!({}),
                    "fork-only" => caps = json!({"sessionCapabilities":{"list":{},"fork":{}}}),
                    "read-only" => caps = json!({"sessionCapabilities":{"list":{}}}),
                    _ => {}
                }
                let mut hello = json!({"protocolVersion":1,"agentCapabilities":caps,"agentInfo":{"name":"arbitrary-provider","version":"fixture"}});
                if mode.starts_with("read-") && mode != "read-unsupported" {
                    hello["_meta"] = json!({"sessionRead":{"supported":true}});
                }
                if mode.starts_with("steering-") {
                    hello["agentCapabilities"]["promptCapabilities"] =
                        json!({"image":true,"embeddedContext":true});
                    hello["agentInfo"] =
                        json!({"name":"@agentclientprotocol/codex-acp","version":"2.13.0"});
                    hello["_meta"] = json!({"steering":{"supported":mode!="steering-unsupported"}});
                    if mode == "steering-old" {
                        hello["agentInfo"]["version"] = json!("2.12.0");
                    }
                    if mode == "steering-unrecognized" {
                        hello["agentInfo"]["name"] = json!("unknown-provider");
                    }
                }
                hello
            }
            "_session/read" => {
                if mode == "read-unsupported" {
                    panic!("An unadvertised read must never be sent");
                }
                let session = request["params"]["sessionId"].as_str().unwrap();
                let cursor = request["params"]["replayFrom"]["type"] == "cursor";
                if mode == "read-large" {
                    let text = "x".repeat(16 * 1024);
                    for _ in 0..5000 {
                        println!(
                            "{}",
                            json!({"jsonrpc":"2.0","method":"session/update","params":{"sessionId":session,"update":{"sessionUpdate":"agent_message_chunk","content":{"type":"text","text":text}}}})
                        );
                    }
                }
                // This prefix must disappear if an invalid cursor retries or
                // the source refuses the read after emitting some updates.
                println!(
                    "{}",
                    json!({"jsonrpc":"2.0","method":"session/update","params":{
                        "sessionId": if mode == "read-foreign" { "foreign" } else {session},
                        "update":{"sessionUpdate":"tool_call","toolCallId":if cursor {"suffix"}else{"base"},"kind":"read","title":"Reading configuration","rawInput":{"path":"config.json"},"_meta":{"provider":{"action":"read"}}}
                    }})
                );
                if mode == "read-error" || mode == "read-invalid" && cursor {
                    println!(
                        "{}",
                        json!({"jsonrpc":"2.0","id":request["id"],"error":{
                            "code":if mode=="read-invalid" {-32602}else{-32603},"message":"fixture refusal",
                            "data":{"reason":if mode=="read-invalid" {"invalid_cursor"}else{"history_read_failed"}}
                        }})
                    );
                    std::io::stdout().flush().unwrap();
                    continue;
                }
                if mode == "read-settings" {
                    json!({"cursorId":"next-read","_meta":{"modelId":"read-model"},"modes":{"currentModeId":"ask","availableModes":[]}})
                } else if mode == "read-legacy" {
                    json!({})
                } else {
                    json!({"cursorId":"next-read"})
                }
            }
            "session/list" if mode == "repeat-cursor" => json!({"sessions":[],"nextCursor":"next"}),
            "session/list" if mode == "conflicting-pages" => {
                if request["params"]["cursor"].is_null() {
                    json!({"sessions":[{"sessionId":"a","cwd":directory}],"nextCursor":"next"})
                } else {
                    json!({"sessions":[{"sessionId":"a","cwd":directory.join("different")},{"sessionId":"b","cwd":directory}]})
                }
            }
            "session/list" if mode == "archive-after" => {
                if request["params"]["cursor"].is_null() {
                    json!({"sessions":[{"sessionId":"a","cwd":directory}],"nextCursor":"next"})
                } else {
                    json!({"sessions":[{"sessionId":"a","cwd":directory,"archived":true},{"sessionId":"a","cwd":directory}]})
                }
            }
            "session/load" | "session/resume" if mode == "wrong-id" => {
                json!({"sessionId":"replacement"})
            }
            "session/list" => {
                if request["params"]["cursor"].is_null() {
                    json!({"sessions":[
                        {"sessionId":"original-a","cwd":directory,"title":"same title"},
                        {"sessionId":"archived","cwd":directory,"title":"must be hidden","archived":true}
                    ],"nextCursor":"next"})
                } else {
                    json!({"sessions":[{"sessionId":"original-a","cwd":directory,"title":"same title"},{"sessionId":"original-b","cwd":directory,"title":"same title"}]})
                }
            }
            "session/load" | "session/resume" if mode.starts_with("recovery-") => {
                // Each connection is a real child. The test changes only the
                // synthetic vendor's state between attempts, never Khor state.
                let fault = std::fs::read_to_string(directory.join("fault")).unwrap_or_default();
                if fault == "disconnect" {
                    return;
                }
                if !fault.is_empty() {
                    println!(
                        "{}",
                        json!({"jsonrpc":"2.0","id":request["id"],"error":{
                            "code":if fault=="login" {-32000}else{-32603},
                            "message":format!("fixture recovery {fault}")
                        }})
                    );
                    std::io::stdout().flush().unwrap();
                    continue;
                }
                configuration(mode, request["params"]["sessionId"].clone())
            }
            "session/new" if mode.starts_with("recovery-") => {
                panic!("A failed recovery must never create a replacement session");
            }
            "session/new" | "session/load" | "session/resume" => configuration(
                mode,
                if method == "session/new" {
                    json!("owned-session")
                } else {
                    request["params"]["sessionId"].clone()
                },
            ),
            "session/fork" => {
                if mode == "no-fork" {
                    panic!("An unadvertised fork must never be sent");
                }
                let id = if mode == "bad-fork" {
                    request["params"]["sessionId"].clone()
                } else {
                    json!("independent-branch")
                };
                configuration(mode, id)
            }
            "_session/steering" => {
                assert_eq!(
                    request["params"]["_meta"]["steering"]["idleBehavior"],
                    "promptRequired"
                );
                assert_eq!(request["params"]["sessionId"], "owned-session");
                match mode {
                    "steering-injected" => json!({"outcome":"injected"}),
                    "steering-idle" => json!({"outcome":"promptRequired","reason":"noRunningTurn"}),
                    "steering-unknown" => json!({"outcome":"something-new"}),
                    _ => panic!("Unadvertised steering must not be requested"),
                }
            }
            "session/prompt" => json!({"stopReason":"end_turn"}),
            "session/cancel" => continue,
            _ => panic!("Unexpected provider operation {method}"),
        };
        println!(
            "{}",
            json!({"jsonrpc":"2.0","id":request["id"],"result":result})
        );
        std::io::stdout().flush().unwrap();
    }
}

fn configuration(mode: &str, id: Value) -> Value {
    let mut value = json!({"sessionId":id});
    if mode == "config-options" {
        value["configOptions"] = json!([
            {"id":"selected-provider-model","name":"Model","category":"model","type":"select","currentValue":"provider-model","options":[{"value":"provider-model","name":"Provider model"}]},
            {"id":"mode","name":"Permissions","category":"mode","type":"select","currentValue":"ask","options":[{"value":"ask","name":"Ask"}]}
        ]);
    } else if mode == "config-meta" {
        value["_meta"] = json!({"modelId":"metadata-model"});
    } else if mode.starts_with("config-") {
        value["models"] = json!({"currentModelId":"legacy-model"});
    }
    value
}
