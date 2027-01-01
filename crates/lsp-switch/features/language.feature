Feature: Language selection
  The language comes from the configuration, or from the root markers of the project.

  Background:
    Given the environment variable "LSP_SWITCH_BACKENDS__RUST_ANALYZER__COMMAND" is '["/absent/rust"]'
    And the environment variable "LSP_SWITCH_BACKENDS__BASEDPYRIGHT__COMMAND" is '["/absent/python"]'

  Scenario: No root marker
    When I run "lsp-switch tee"
    Then the command fails
    And stderr contains "no root marker"

  Scenario: The root marker selects the language
    Given the empty file "pyproject.toml"
    When I run "lsp-switch tee"
    Then stderr contains "cannot start `/absent/python`"

  Scenario: The nearest root marker wins
    Given the empty file "pyproject.toml"
    And the empty file "native/Cargo.toml"
    And the current directory is "native"
    When I run "lsp-switch tee"
    Then stderr contains "cannot start `/absent/rust`"

  Scenario: Root markers of two languages in one directory
    Given the empty file "pyproject.toml"
    And the empty file "Cargo.toml"
    When I run "lsp-switch tee"
    Then the command fails
    And stderr contains "more than one language (python, rust): set `--language`"
    When I run "lsp-switch tee --language python"
    Then stderr contains "cannot start `/absent/python`"

  Scenario: A variable selects the language, for editors that cannot pass arguments
    Given the environment variable "LSP_SWITCH_LANGUAGE" is "rust"
    When I run "lsp-switch-tee"
    Then stderr contains "cannot start `/absent/rust`"

  Scenario: An unknown language
    When I run "lsp-switch tee --language cobol"
    Then the command fails
    And stderr contains "language `cobol` is not defined"
