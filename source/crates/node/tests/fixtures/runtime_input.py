"""Closed ACP fixture: one held foreground prompt, no model or user files."""
import json
import sys

pending = None
model = "first"


def send(value):
    print(json.dumps(value), flush=True)


def result(request, value):
    send({"jsonrpc": "2.0", "id": request["id"], "result": value})


def note(session, who, text):
    send({"jsonrpc": "2.0", "method": "session/update", "params": {
        "sessionId": session, "update": {"sessionUpdate": who,
        "content": {"type": "text", "text": text}}}})


def options():
    return [{"id": "model", "name": "Model", "category": "model", "type": "select",
             "currentValue": model, "options": [{"value": key, "name": key} for key in ["first", "second"]]}]


for line in sys.stdin:
    request = json.loads(line)
    method = request.get("method")
    params = request.get("params", {})
    if method is None and request.get("id") == "fixture-permission":
        result(pending, {"stopReason": "end_turn"})
        pending = None
        continue
    if method == "initialize":
        result(request, {"protocolVersion": 1, "agentCapabilities": {},
                         "agentInfo": {"name": "@agentclientprotocol/codex-acp", "version": "2.13.0"},
                         "_meta": {"steering": {"supported": True}}})
    elif method == "session/new":
        result(request, {"sessionId": "fixture-runtime", "configOptions": options()})
    elif method == "session/set_config_option":
        model = params["value"]
        result(request, {"configOptions": options()})
    elif method == "session/prompt":
        text = params["prompt"][0]["text"]
        note(params["sessionId"], "agent_message_chunk", "started:" + text)
        if text in ("first", "blocked"):
            pending = request
            if text == "blocked":
                send({"jsonrpc": "2.0", "id": "fixture-permission", "method": "session/request_permission", "params": {
                    "sessionId": params["sessionId"], "toolCall": {"toolCallId": "fixture-tool"},
                    "options": [{"optionId": "allow", "name": "Allow", "kind": "allow_once"}]}})
        else:
            result(request, {"stopReason": "end_turn"})
    elif method == "_session/steering":
        assert params["_meta"]["steering"]["idleBehavior"] == "promptRequired"
        if pending is None:
            result(request, {"outcome": "promptRequired", "reason": "noRunningTurn"})
        else:
            assert pending["params"]["prompt"][0]["text"] != "blocked", "must not steer a pending permission"
            text = params["prompt"][0]["text"]
            note(params["sessionId"], "user_message_chunk", text)
            if text == "release":
                # Foreground completion intentionally races the steer receipt.
                result(pending, {"stopReason": "end_turn"})
                pending = None
            result(request, {"outcome": "injected"})
    elif method == "session/cancel":
        if pending:
            result(pending, {"stopReason": "cancelled"})
            pending = None
