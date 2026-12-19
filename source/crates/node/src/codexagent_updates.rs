//! Codex 0.163 app-server items -> ACP v1 updates. No execution or approval here.
use agent_client_protocol::schema::v1::{ContentBlock, SessionUpdate};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Updates {
    output: HashMap<String, String>,
    messages: HashSet<String>,
    phases: HashMap<String, String>,
    summaries: HashSet<String>,
}
fn text(value: &str) -> Value {
    json!({"type":"content","content":{"type":"text","text":value}})
}
fn status(item: &Value, completed: bool) -> &'static str {
    if !item["error"].is_null() || item["exitCode"].as_i64().is_some_and(|n| n != 0) {
        return "failed";
    }
    match item["status"].as_str().unwrap_or("") {
        "failed" | "declined" | "cancelled" | "canceled" => "failed",
        "completed" => "completed",
        _ if completed => "completed",
        _ => "in_progress",
    }
}
/// Namespaced ACP metadata survives both live delivery and journal replay.
fn message(body: &str, id: Option<&str>, phase: Option<&str>, summary: bool) -> Value {
    let kind = if summary {
        "reasoning_summary"
    } else {
        match phase {
            Some("commentary") => "commentary",
            Some("partial_answer") => "partial_answer",
            Some("final_answer") => "final_answer",
            _ => "answer",
        }
    };
    json!({"sessionUpdate":if summary {"agent_thought_chunk"} else {"agent_message_chunk"},
        "messageId":id,"content":{"type":"text","text":body},
        "_meta":{"io.khor.message":{"source":"codex-app-server","kind":kind}}})
}
impl Updates {
    pub(super) fn take(&mut self, method: &str, params: &Value) -> Vec<SessionUpdate> {
        let mut values = Vec::new();
        match method {
            "item/agentMessage/delta" | "item/reasoning/summaryTextDelta" => {
                if let Some(delta) = params["delta"].as_str().filter(|s| !s.is_empty()) {
                    let id = params["itemId"].as_str();
                    let summary = method == "item/reasoning/summaryTextDelta";
                    if let Some(id) = id {
                        if summary {
                            self.summaries.insert(id.into());
                        } else {
                            self.messages.insert(id.into());
                        }
                    }
                    let phase = id.and_then(|id| self.phases.get(id)).map(String::as_str);
                    values.push(message(delta, id, phase, summary));
                }
            }
            // Raw reasoning is not public summary content. Never journal it.
            "item/reasoning/textDelta" => {}
            "thread/tokenUsage/updated" => {
                let usage = &params["tokenUsage"];
                if let (Some(used), Some(size)) = (
                    usage["last"]["totalTokens"].as_u64(),
                    usage["modelContextWindow"].as_u64().filter(|n| *n > 0),
                ) {
                    values.push(json!({"sessionUpdate":"usage_update","used":used,"size":size}));
                }
            }
            "turn/plan/updated" => {
                if let Some(plan) = params["plan"].as_array() {
                    let entries: Vec<Value> = plan.iter().filter_map(|step| Some(json!({"content":step["step"].as_str()?,"priority":"medium","status":match step["status"].as_str()? {"inProgress"=>"in_progress","completed"=>"completed",_=>"pending"}}))).collect();
                    values.push(json!({"sessionUpdate":"plan","entries":entries}));
                }
            }
            "item/commandExecution/outputDelta" | "item/fileChange/outputDelta" => {
                if let (Some(id), Some(delta)) =
                    (params["itemId"].as_str(), params["delta"].as_str())
                {
                    let output = self.output.entry(id.into()).or_default();
                    if output.len() < 96 * 1024 {
                        let mut end = delta.len().min(96 * 1024 - output.len());
                        while !delta.is_char_boundary(end) {
                            end -= 1;
                        }
                        output.push_str(&delta[..end]);
                        if end < delta.len() {
                            output.push_str(khor_catalog::msg::console_output_cut());
                        }
                    }
                    values.push(json!({"sessionUpdate":"tool_call_update","toolCallId":id,"content":[text(output)]}));
                }
            }
            "item/started" | "item/completed" => {
                let item = &params["item"];
                let (Some(id), Some(kind)) = (item["id"].as_str(), item["type"].as_str()) else {
                    return vec![];
                };
                let completed = method == "item/completed";
                if kind == "agentMessage" {
                    if let Some(phase) = item["phase"].as_str() {
                        self.phases.insert(id.into(), phase.into());
                    }
                    if completed && !self.messages.remove(id) {
                        if let Some(body) = item["text"].as_str() {
                            values.push(message(
                                body,
                                Some(id),
                                self.phases.get(id).map(String::as_str),
                                false,
                            ));
                        }
                    }
                    if completed {
                        self.phases.remove(id);
                    }
                } else if kind == "reasoning" {
                    if completed && !self.summaries.remove(id) {
                        for summary in item["summary"].as_array().into_iter().flatten() {
                            if let Some(text) = summary
                                .as_str()
                                .or_else(|| summary["text"].as_str())
                                .filter(|s| !s.trim().is_empty())
                            {
                                values.push(message(text, Some(id), None, true));
                            }
                        }
                    }
                } else if !matches!(kind, "userMessage" | "") {
                    let title = item["command"]
                        .as_str()
                        .or_else(|| item["title"].as_str())
                        .or_else(|| item["tool"].as_str())
                        .or_else(|| item["name"].as_str())
                        .unwrap_or(kind);
                    let tool_kind = match kind {
                        "commandExecution" => "execute",
                        "fileChange" => "edit",
                        "webSearch" => "search",
                        "imageView" => "read",
                        _ => "other",
                    };
                    let mut content = Vec::new();
                    let partial = if completed {
                        self.output.remove(id)
                    } else {
                        None
                    };
                    if let Some(output) = item["aggregatedOutput"].as_str().or(partial.as_deref()) {
                        content.push(text(output));
                    }
                    if let Some(result) = item["result"]["content"].as_array() {
                        content.extend(result.iter().filter_map(|c| {
                            serde_json::from_value::<ContentBlock>(c.clone())
                                .ok()
                                .map(|block| json!({"type":"content","content":block}))
                        }));
                    }
                    if kind == "imageGeneration" && completed {
                        if let Some(data) = item["result"].as_str().filter(|data| !data.is_empty())
                        {
                            content.push(json!({"type":"content","content":{"type":"image","mimeType":"image/png","data":data}}));
                        }
                    }
                    if let Some(error) = item["error"]["message"].as_str() {
                        content.push(text(error));
                    }
                    let locations: Vec<Value> = item["changes"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|c| c["path"].as_str().map(|p| json!({"path":p})))
                        .collect();
                    // Pixels already travel in canonical ACP content. Retain the
                    // app-server metadata without a second base64 copy in the frame.
                    let mut raw_output = item.clone();
                    if kind == "imageGeneration" && completed && !content.is_empty() {
                        if let Some(object) = raw_output.as_object_mut() {
                            object.remove("result");
                        }
                    }
                    if kind == "mcpToolCall" {
                        if let Some(blocks) = raw_output["result"]["content"].as_array_mut() {
                            blocks.retain(|block| {
                                serde_json::from_value::<ContentBlock>(block.clone()).is_err()
                            });
                        }
                    }
                    let raw_input = if kind == "commandExecution" {
                        json!({"command":item["command"],"cwd":item["cwd"]})
                    } else {
                        item["arguments"].clone()
                    };
                    values.push(json!({"sessionUpdate":if completed {"tool_call_update"} else {"tool_call"},"toolCallId":id,
                        "title":title,"kind":tool_kind,"status":status(item, completed),"rawInput":raw_input,"rawOutput":raw_output,"content":content,"locations":locations}));
                }
            }
            _ => {}
        }
        values
            .into_iter()
            .filter_map(|value| serde_json::from_value(value).ok())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn value(update: SessionUpdate) -> Value {
        serde_json::to_value(update).unwrap()
    }
    #[test]
    fn public_summaries_and_message_phases_never_include_raw_reasoning() {
        let mut updates = Updates::default();
        assert!(
            updates
                .take(
                    "item/reasoning/textDelta",
                    &json!({"itemId":"r","delta":"private raw"})
                )
                .is_empty()
        );
        let summary = value(
            updates
                .take(
                    "item/reasoning/summaryTextDelta",
                    &json!({"itemId":"r","delta":"public summary"}),
                )
                .remove(0),
        );
        assert_eq!(
            summary["_meta"]["io.khor.message"]["kind"],
            "reasoning_summary"
        );
        assert_eq!(summary["messageId"], "r");
        assert!(updates.take("item/completed", &json!({"item":{"id":"r","type":"reasoning","summary":["public summary"],"content":["private raw"]}})).is_empty());
        updates.take(
            "item/started",
            &json!({"item":{"id":"m","type":"agentMessage","phase":"partial_answer"}}),
        );
        let answer = value(
            updates
                .take(
                    "item/agentMessage/delta",
                    &json!({"itemId":"m","delta":"delivered part"}),
                )
                .remove(0),
        );
        assert_eq!(answer["_meta"]["io.khor.message"]["kind"], "partial_answer");
        assert_eq!(answer["messageId"], "m");
        let progress=value(updates.take("item/completed", &json!({"item":{"id":"p","type":"agentMessage","phase":"commentary","text":"checking"}})).remove(0));
        assert_eq!(progress["_meta"]["io.khor.message"]["kind"], "commentary");
    }
    #[test]
    fn completes_commands_mcp_and_file_patches_and_preserves_plan() {
        let mut u = Updates::default();
        let start = u.take("item/started", &json!({"item":{"id":"cmd","type":"commandExecution","command":"false","cwd":"/work","status":"inProgress"}}));
        assert_eq!(value(start[0].clone())["kind"], "execute");
        assert_eq!(
            value(
                u.take(
                    "item/commandExecution/outputDelta",
                    &json!({"itemId":"cmd","delta":"one "})
                )
                .remove(0)
            )["content"][0]["content"]["text"],
            "one "
        );
        let done = value(u.take("item/completed", &json!({"item":{"id":"cmd","type":"commandExecution","command":"false","status":"completed","exitCode":1,"aggregatedOutput":"one two"}})).remove(0));
        assert_eq!(done["status"], "failed");
        assert_eq!(done["content"][0]["content"]["text"], "one two");
        let patch = value(u.take("item/completed", &json!({"item":{"id":"edit","type":"fileChange","status":"completed","changes":[{"path":"/work/a","kind":{"type":"update"},"diff":"@@ -12 +12 @@\n-old\n+new"}]}})).remove(0));
        assert_eq!(
            patch["rawOutput"]["changes"][0]["diff"],
            "@@ -12 +12 @@\n-old\n+new"
        );
        assert_eq!(patch["locations"][0]["path"], "/work/a");
        let plan = value(
            u.take(
                "turn/plan/updated",
                &json!({"plan":[{"step":"verify","status":"inProgress"}]}),
            )
            .remove(0),
        );
        assert_eq!(plan["entries"][0]["status"], "in_progress");
        let mcp = value(u.take("item/completed", &json!({"item":{"id":"mcp","type":"mcpToolCall","tool":"search","status":"completed","result":{"content":[{"type":"text","text":"result"}]}}})).remove(0));
        assert_eq!(mcp["content"][0]["content"]["text"], "result");
    }
    #[test]
    fn generated_images_and_mcp_media_become_standard_acp_content() {
        let mut updates = Updates::default();
        let generated=value(updates.take("item/completed",&json!({"item":{"id":"image","type":"imageGeneration","status":"completed","result":"aGVsbG8="}})).remove(0));
        assert_eq!(generated["content"][0]["content"]["type"], "image");
        assert_eq!(generated["content"][0]["content"]["data"], "aGVsbG8=");
        assert!(generated["rawOutput"].get("result").is_none());
        let mcp=value(updates.take("item/completed",&json!({"item":{"id":"mcp","type":"mcpToolCall","tool":"render","result":{"content":[{"type":"image","mimeType":"image/png","data":"aGVsbG8="},{"type":"audio","mimeType":"audio/wav","data":"aGVsbG8="}]}}})).remove(0));
        assert_eq!(mcp["content"].as_array().unwrap().len(), 2);
        assert_eq!(mcp["content"][1]["content"]["type"], "audio");
    }
    #[test]
    fn message_completion_is_not_duplicated_and_unknown_updates_are_ignored() {
        let mut u = Updates::default();
        assert_eq!(
            u.take(
                "item/agentMessage/delta",
                &json!({"itemId":"msg","delta":"hi"})
            )
            .len(),
            1
        );
        assert!(
            u.take(
                "item/completed",
                &json!({"item":{"id":"msg","type":"agentMessage","text":"hi"}})
            )
            .is_empty()
        );
        assert_eq!(
            u.take(
                "item/completed",
                &json!({"item":{"id":"other","type":"agentMessage","text":"fallback"}})
            )
            .len(),
            1
        );
        assert!(u.take("future/notification", &json!({})).is_empty());
    }
}
