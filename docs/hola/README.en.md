# Hola Language Documentation

English | [中文](./README.md)

Hola (HighOrder Language) is the declarative application description language of
the HighOrder platform. A `.hola` file is made of **objects**. Each object
contains properties and child objects.

This directory contains the language specification and reference documentation
migrated from `highorder-legacy/docs/docs/hola`. The detailed reference pages are
currently written in Chinese; this README is the English entry point.

## Document map

| Document | Contents | Status |
|---|---|---|
| [language-spec.md](./language-spec.md) | Lexing, objects, properties, lists, literals, `{{ }}` expressions | Implemented syntax |
| [design.md](./design.md) | Document layer / runtime boundary, expressions, flow, system objects | Design conventions |
| [expressions.md](./expressions.md) | Expression entry points, grammar, precedence, semantics, compatibility | Draft specification |
| [grammar.ebnf](./grammar.ebnf) | Formal grammar | Executable cases in `crates/hola_parser/tests/syntax/`; change both together |
| [namespace.md](./namespace.md) | Namespaces in type names (`System.String`) | Syntax implemented; compiler conversion needs work |
| [io-objects.md](./io-objects.md) | `Program` entry, `ConsoleOut`/`ConsoleInput` console I/O | v0 implemented |
| [builtin-objects.md](./builtin-objects.md) | Core objects, data model, commands, events, built-in functions | Runtime reference |
| [query-objects.md](./query-objects.md) | `Query`, `Foreach`, `Match`, `Expr`, `Format`, etc. | Runtime reference |
| [ui-objects.md](./ui-objects.md) | UI containers, content, inputs, and styles | Runtime reference |
| [page.md](./page.md) | Page: the URL is the entry; render-tree JSON to the client, events back to the same URL; `name`/`meta`/`values`, `effects`, whole tree + diff | Draft spec; render tree and renderer implemented |
| [examples/](./examples/) | Small, directly readable Hola examples | Implemented syntax |

## Reading order

1. Read `language-spec.md` to learn objects, properties, and values.
2. Read `design.md` to understand the document-layer / runtime boundary.
3. Read `expressions.md` to understand `{{ ... }}`, legacy string expression
   slots, and templates.
4. For command-line programs, read `io-objects.md` to understand the `Program`
   entry and `ConsoleOut` / `ConsoleInput`.
5. Read `builtin-objects.md`, `query-objects.md`, and `ui-objects.md` to learn
   what default objects such as `Page`, `Modal`, `Query`, `Foreach`,
   `UpdateObject`, `Column`, and `Button` do.

## Design conventions

Language and runtime conventions (document layer, expressions, flow, system
objects) live in [`design.md`](./design.md); the detailed reference pages are
currently written in Chinese.

## Migration notes

Migrated from `highorder-legacy/docs/docs/hola`:

- `language-spec.md`: migrated with corrections for comments, namespaces,
  expression scope, and implementation status;
- `hola-grammar.ebnf` / `.peg`: migrated as-is as the formal grammar reference;
- `NAMESPACE_FEATURE.md`: migrated as `namespace.md`;
- `examples/*.hola`: migrated as-is.

`expressions.md`, `builtin-objects.md`, `query-objects.md`, and `ui-objects.md`
are new reference documents. `README.md` is the Chinese version of this file.
