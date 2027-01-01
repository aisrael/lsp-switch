Feature: Configuration layers
  Flags override environment variables, which override config.toml, which overrides the defaults.

  Scenario: Without a file, the defaults apply
    When I run "lsp-switch config show"
    Then the command succeeds
    And stdout contains 'daemon.idle_timeout_secs = 300 # default'
    And stdout contains 'openapi.listen = "unix" # default'
    And stdout contains 'backends.rust-analyzer.command = ["rust-analyzer"] # default'

  Scenario: The default file overrides a default and keeps the other values
    Given the default config file:
      """
      [daemon]
      idle_timeout_secs = 10
      """
    When I run "lsp-switch config show"
    Then the command succeeds
    And stdout contains 'daemon.idle_timeout_secs = 10 # file '
    And stdout contains 'openapi.listen = "unix" # default'

  Scenario Outline: A later layer wins
    Given the config file "my.toml":
      """
      [daemon]
      idle_timeout_secs = 10
      """
    And the environment variable "<name>" is "20"
    When I run "lsp-switch <flags> config show"
    Then the command succeeds
    And stdout contains '<line>'

    Examples:
      | name                                  | flags                                     | line                                                                            |
      | UNRELATED                             | --config my.toml                          | daemon.idle_timeout_secs = 10 # file my.toml                                    |
      | LSP_SWITCH_DAEMON__IDLE_TIMEOUT_SECS  | --config my.toml                          | daemon.idle_timeout_secs = 20 # env LSP_SWITCH_DAEMON__IDLE_TIMEOUT_SECS        |
      | LSP_SWITCH_DAEMON__IDLE_TIMEOUT_SECS  | --config my.toml --idle-timeout-secs 30   | daemon.idle_timeout_secs = 30 # flag --idle-timeout-secs                        |

  Scenario: LSP_SWITCH_CONFIG selects the file
    Given the config file "other.toml":
      """
      openapi.listen = "127.0.0.1:8750"
      """
    And the environment variable "LSP_SWITCH_CONFIG" is "other.toml"
    When I run "lsp-switch config show"
    Then stdout contains 'openapi.listen = "127.0.0.1:8750" # file other.toml'

  Scenario: A variable can name a backend that has a hyphen
    Given the environment variable "LSP_SWITCH_BACKENDS__RUST_ANALYZER__COMMAND" is '["ra", "-v"]'
    When I run "lsp-switch config show"
    Then stdout contains 'backends.rust-analyzer.command = ["ra", "-v"] # env '

  Scenario: A value that looks like a number stays a string for a string key
    Given the environment variable "LSP_SWITCH_DAEMON__SOCKET" is "123"
    When I run "lsp-switch config show"
    Then stdout contains 'daemon.socket = "123" # env '

  Scenario Outline: A bad file is an error
    Given the config file "bad.toml":
      """
      <content>
      """
    When I run "lsp-switch --config bad.toml config show"
    Then the command fails
    And stderr contains '<message>'

    Examples:
      | content                        | message                                 |
      | daemon.idle = 1                | unknown field `idle`                    |
      | daemon.idle_timeout_secs = "x" | invalid type                            |
      | languages.go.backends = ["g"]  | backend `g`, which is not defined       |
      | backends.g.command = []        | backend `g` has no command              |

  Scenario: An unknown variable is an error
    Given the environment variable "LSP_SWITCH_DAEMON__IDLE" is "1"
    When I run "lsp-switch config show"
    Then the command fails
    And stderr contains 'env LSP_SWITCH_DAEMON__IDLE'

  Scenario: A file that was asked for must exist
    When I run "lsp-switch --config absent.toml config show"
    Then the command fails
    And stderr contains 'cannot read absent.toml'
