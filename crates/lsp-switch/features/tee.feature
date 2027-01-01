Feature: tee with one client
  `lsp-switch tee` replaces a language server in an editor. `lsp-switch-tee` does the same.

  Scenario Outline: An editor session
    Given a project whose language server has the script:
      """
      {"rules": [{"method": "initialize",
                  "result": {"capabilities": {"hoverProvider": true}}},
                 {"method": "textDocument/hover",
                  "send": [{"id": "s1", "method": "workspace/configuration", "params": {"items": [{}]}},
                           {"method": "window/logMessage", "params": {"type": 3, "message": "hi"}}],
                  "result": {"contents": "a hover"}}]}
      """
    When I start "<command>"
    And I send:
      """
      {"jsonrpc": "2.0", "id": "a", "method": "initialize", "params": {"capabilities": {}}}
      """
    Then I receive:
      """
      {"jsonrpc": "2.0", "id": "a", "result": {"capabilities": {"hoverProvider": true}}}
      """
    When I send:
      """
      {"jsonrpc": "2.0", "method": "initialized", "params": {}}
      {"jsonrpc": "2.0", "id": "b", "method": "textDocument/hover", "params": {}}
      """
    Then I receive:
      """
      {"jsonrpc": "2.0", "id": 3, "method": "workspace/configuration", "params": {"items": [{}]}}
      {"jsonrpc": "2.0", "method": "window/logMessage", "params": {"type": 3, "message": "hi"}}
      {"jsonrpc": "2.0", "id": "b", "result": {"contents": "a hover"}}
      """
    When I send:
      """
      {"jsonrpc": "2.0", "id": 3, "result": [null]}
      {"jsonrpc": "2.0", "id": "c", "method": "shutdown"}
      {"jsonrpc": "2.0", "method": "exit"}
      """
    Then I receive:
      """
      {"jsonrpc": "2.0", "id": "c", "result": null}
      """
    And the connection closes
    And the command succeeds

    Examples:
      | command                |
      | lsp-switch tee         |
      | lsp-switch tee --stdio |
      | lsp-switch-tee         |
      | lsp-switch-tee --stdio |

  Scenario Outline: A slow request does not block others, and the editor can cancel it
    Given a project whose language server has the script:
      """
      {"rules": [{"method": "slow", "hold": true}, {"method": "fast", "result": 1}]}
      """
    When I start "<command>"
    And I initialize the session
    And I send:
      """
      {"jsonrpc": "2.0", "id": 1, "method": "slow"}
      {"jsonrpc": "2.0", "id": 2, "method": "fast"}
      """
    Then I receive:
      """
      {"jsonrpc": "2.0", "id": 2, "result": 1}
      """
    When I send:
      """
      {"jsonrpc": "2.0", "method": "$/cancelRequest", "params": {"id": 1}}
      """
    Then I receive:
      """
      {"jsonrpc": "2.0", "id": 1, "error": {"code": -32800, "message": "cancelled"}}
      """

    Examples:
      | command        |
      | lsp-switch tee |
      | lsp-switch-tee |

  Scenario Outline: A crash of the language server ends the command
    Given a project whose language server has the script:
      """
      {"rules": [{"method": "crash", "stderr": "the server panicked", "exit": 101}]}
      """
    When I start "<command>"
    And I initialize the session
    And I send:
      """
      {"jsonrpc": "2.0", "id": 1, "method": "crash"}
      """
    Then I receive:
      """
      {"jsonrpc": "2.0", "id": 1, "error": {"code": -32603, "message": "the language server stopped"}}
      """
    And the connection closes
    And the command fails
    And stderr contains "the server panicked"
    And stderr contains "error: a language server stopped unexpectedly"

    Examples:
      | command        |
      | lsp-switch tee |
      | lsp-switch-tee |

  Scenario: The log can go to a file
    Given a project whose language server has the script:
      """
      {"rules": [{"method": "crash", "stderr": "the server panicked", "exit": 101}]}
      """
    When I start "lsp-switch-tee --log-file tee.log"
    And I initialize the session
    And I send:
      """
      {"jsonrpc": "2.0", "id": 1, "method": "crash"}
      """
    Then the command fails
    And the file "tee.log" contains "the server panicked"
    And stderr does not contain "the server panicked"

  Scenario Outline: The version, which some editors ask for first
    When I run "<command> --version"
    Then the command succeeds
    And stdout contains "<command> 0."

    Examples:
      | command        |
      | lsp-switch     |
      | lsp-switch-tee |

  Scenario: A language server that does not exist
    Given the environment variable "LSP_SWITCH_BACKENDS__RUST_ANALYZER__COMMAND" is '["/absent/server"]'
    When I run "lsp-switch tee --language rust"
    Then the command fails
    And stderr contains "cannot start `/absent/server`"
