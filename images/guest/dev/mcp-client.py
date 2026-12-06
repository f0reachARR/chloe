#!/usr/bin/env python3
"""A minimal MCP client for mcp-test.sh: calls one tool over Streamable HTTP.

    mcp-client.py URL TOKEN TOOL [JSON_ARGUMENTS]

Prints the text of the result, or "HTTP <status>" when the server refuses the request.
It does not declare the tasks capability, so tools answer within the call.
"""

import json
import sys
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
    url, token, tool = sys.argv[1:4]
    arguments = json.loads(sys.argv[4]) if len(sys.argv) > 4 else {}
    try:
        init, session = post(url, token, {
            "jsonrpc": "2.0", "id": 1, "method": "initialize",
            "params": {"protocolVersion": PROTOCOL, "capabilities": {},
                       "clientInfo": {"name": "mcp-test", "version": "0"}},
        })
        post(url, token, {"jsonrpc": "2.0", "method": "notifications/initialized"}, session)
        result, _ = post(url, token, {
            "jsonrpc": "2.0", "id": 2, "method": "tools/call",
            "params": {"name": tool, "arguments": arguments},
        }, session)
    except urllib.error.HTTPError as error:
        print(f"HTTP {error.code} {error.headers.get('WWW-Authenticate', '')}")
        return
    if "error" in result:
        print("ERROR", json.dumps(result["error"]))
        return
    for block in result["result"].get("content", []):
        if block.get("type") == "text":
            print(block["text"])


if __name__ == "__main__":
    main()
