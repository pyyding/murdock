# Dependency specs

How ⌘-click (`intel peek`) finds a name that a library declares. Each file here covers one
ecosystem: which import lines bring a name in, where the library's source is kept on this
machine, how a version is chosen, where the docs are when there is no source, which names are built into the language, and
which files of a project say what its import shortcuts stand for (`[[shortcut]]`), and which lock file and which public registry
give the code of a library that is not here (`[[lock]]`, `[registry]`), or, with no lock file, which libraries may be private and get no
link (`whose`, `[[registry.beside]]`). The format
is the comments of `crates/core/src/intel/deps/spec.rs`. Nothing in Murdock's code knows a language.

A file here is bundled into the binary. Your own copy goes in `~/.config/murdock/deps/`, and a
repository's own in `.murdock/deps/`; a file with the same `name` replaces the bundled one,
but a repository's own cannot name a registry.
`murdock intel deps [PATH]` shows what each spec finds on this machine.
