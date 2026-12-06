#!/usr/bin/env python3
"""A minimal MCP client for mcp-test.sh: calls one tool over Streamable HTTP.

    mcp-client.py [--tasks] URL TOKEN TOOL [JSON_ARGUMENTS]

Prints the text of the result, or "HTTP <status>" when the server refuses the request.
With --tasks it declares the tasks extension (SEP-2663); a tool that answers with a task is
polled with tasks/get until it ends, and "task: <status>" is printed before the result.
"""

import json
import sys
import time
import urllib.error
import urllib.request

PROTOCOL = "2025-06-18"


def post(url, token, body, session=None):
    headers = {
        "Content-Type": "application/json",
        "Accept": "application/json, text/event-stream",
        "MCP-Protocol-Version": PROTOCOL,
        "Authorization": f"Bearer {token}",
    }
    if session:
        headers["Mcp-Session-Id"] = session
    request = urllib.request.Request(url, data=json.dumps(body).encode(), headers=headers)
    with urllib.request.urlopen(request, timeout=600) as response:
        text = response.read().decode()
        session = response.headers.get("Mcp-Session-Id", session)
    if not text.strip():
        return None, session
    # A Streamable HTTP response is JSON or a stream of events; take the JSON-RPC response.
    if text.lstrip().startswith("{"):
        return json.loads(text), session
    for line in text.splitlines():
        if line.startswith("data:"):
            data = line[5:].strip()
            if data:
                message = json.loads(data)
                if "id" in message:
                    return message, session
    return None, session


def main():
    args = sys.argv[1:]
    tasks = args[0] == "--tasks"
    if tasks:
        args = args[1:]
    url, token, tool = args[:3]
    arguments = json.loads(args[3]) if len(args) > 3 else {}
    capabilities = {"extensions": {"io.modelcontextprotocol/tasks": {}}} if tasks else {}
    try:
        init, session = post(url, token, {
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": PROTOCOL, "capabilities": capabilities,
                       "clientInfo": {"name": "mcp-test", "version": "0"}},
        })
        post(url, token, {"jsonrpc": "2.0", "method": "notifications/initialized"}, session)
        response, _ = post(url, token, {
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        }, session)
        if "error" in response:
            print("ERROR", json.dumps(response["error"]))
            return
        result = response["result"]
        if result.get("resultType") == "task":
            task_id = result["taskId"]  # the task is flattened into the result
            request_id = 3
            while True:
                time.sleep(1)
                polled, _ = post(url, token, {
                    "jsonrpc": "2.0", "id": request_id, "method": "tasks/get",
                    "params": {"taskId": task_id},
                }, session)
                request_id += 1
                if "error" in polled:
                    print("ERROR", json.dumps(polled["error"]))
                    return
                status = polled["result"]["status"]
                if status not in ("working", "input_required"):
                    print(f"task: {status}")
                    result = polled["result"].get("result", {})
                    break
    except urllib.error.HTTPError as error:
        print(f"HTTP {error.code} {error.headers.get('WWW-Authenticate', '')}")
        return
    for block in result.get("content", []):
        if block.get("type") == "text":
            print(block["text"])


if __name__ == "__main__":
    main()
