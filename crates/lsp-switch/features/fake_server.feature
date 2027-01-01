Feature: Fake language server
  Later scenarios use a scripted fake server as the backend. This checks the fake itself.

  Scenario: The fake server answers over stdio as its script says
    Given a fake server with the script:
      """
      {"rules": [{"method": "textDocument/hover",
                  "send": [{"method": "window/logMessage", "params": {"type": 3, "message": "hi"}}],
                  "result": {"contents": "a hover"}}]}
      """
    When I send these messages to the fake server:
      """
      {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}
      {"jsonrpc": "2.0", "id": 2, "method": "textDocument/hover", "params": {}}
      {"jsonrpc": "2.0", "id": 3, "method": "shutdown"}
      {"jsonrpc": "2.0", "method": "exit"}
      """
    Then the fake server exits with success
    And the fake server sent, in order:
      """
      {"jsonrpc": "2.0", "id": 1, "result": {"capabilities": {}, "serverInfo": {"name": "fake"}}}
      {"jsonrpc": "2.0", "method": "window/logMessage", "params": {"type": 3, "message": "hi"}}
      {"jsonrpc": "2.0", "id": 2, "result": {"contents": "a hover"}}
      {"jsonrpc": "2.0", "id": 3, "result": null}
      """
