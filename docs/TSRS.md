# How web-ls uses tsrs

`vendor/tsrs` has the crates of [tsrs](https://github.com/oxc-project/tsrs) this server needs, without their tests, and
with patches. `vendor/tsrs/UPSTREAM` names the commit. The branch `tsrs-upstream` has the same files without the patches:
push it along with `main`, since updates start from it.

```sh
git diff tsrs-upstream:vendor/tsrs main:vendor/tsrs   # all patches
```

They add:

1. more public items in `tsrs_ls` and `tsrs_lsproto`
2. `tsrs_ls::importable`: a query of the auto-import index, and the path that an automatic import has for a file
3. `tsrs_lint::engine::lint_program_file`
4. `tsrs_contentmapper::BuiltinContentMappers`: mappers that run inside the process, and may depend on the configuration of
   the project (`SourceFileParseOptions::mapper_options`, which is in the keys of the parse caches)
5. `tsrs_lsp::extension`: the seam `web_ls` plugs into
6. code embedded in source files, and files they refer to without importing them: these are checked, but not emitted, and need
   not be in a list of the project
7. a successful end of `tsrs_lsp`'s server when `exit` follows `shutdown`
8. the text of the embedded libraries for the client (`workspace/textDocumentContent`)
9. the requests of the type hierarchy, and formatting, answered by the extension
10. `LanguageService::add_missing_imports`; a default export that a file uses under two names is imported under the first
11. unfinished code does not stop a request: tokens (`tsrs_astnav`, the token cache of `tsrs_ast`), and an import that is
   added to a file with only a comment
12. moving a file: an import that a mapper generated does not cost the file its other edits
13. the parameter that a `@param` names, if the function is the value of a variable or property
14. auto-imports of `export { a as b }`, where the file has another `b`, and in JavaScript of what a file exports both by
   name and as the default
15. `tsrs_project`: if a version of TypeScript before 6 is installed, a configuration that does not set `strict`, `types` or
    `rootDir` gets the defaults of that version, and a package that is installed in `@types` later is loaded
16. an end of `tsrs_lsp`'s server within seconds of the end of its input, a signal or `exit`, also if work goes on that does
   not look at its context
17. `baseUrl`, which TypeScript 7 removed, still takes part in resolving modules, as `paths`; with it and
   `moduleResolution: node`, an import also finds what the `exports` of a package do not list; its error 5102 stays
18. renaming: the extension can refuse a rename, preparing one tries it, names that only a mapper wrote are refused, and
    so is what the check of the first project refuses
19. the type definition of a function whose return type has no declaration, such as `void`, is the function
20. `LanguageService::declare_members`, which declares members in a class and imports their types, and
   `Checker::get_base_constructors`; a setter with a pattern as its parameter can be declared
21. going to implementations: the searches of one request share what they have in common
22. references, renames and moved files also search the other configs that a `tsconfig.json` lists for the same sources;
    they stay loaded while a file of theirs or of a config next to them is open
23. a project that is behind by several changed files follows them one by one instead of being built again
24. the errors of a file stay what its check found, as in TypeScript's program, so the diagnostics checker can also answer
    questions about types, and the fixes of a whole file take their errors from it: a checker that answered other requests
    can have errors that the editor does not show
25. the text of files that only closed projects had is released 30 seconds after the last change
26. after that, the threads return the memory that was freed to the system
27. implementations that several projects find are the same if their names are at the same place, not the code around them
28. a rename that the project of the file refuses is not asked for in other projects; a project that a search loads is asked
    at the position of the request if it has the file, as one that was loaded before is, and both at the definition, too,
    if they find another name there; the first name of a file is not taken for its module
29. auto-imports offer the exports of files that only another config of 22 lists, if that one lists all that the project
    starts from; the files are read when auto-imports are asked for, and not added to a program
30. changes on disk: a package installed after an edit, one that is replaced, the configurations and the version of
    TypeScript that packages have, and the paths of automatic imports after a configuration changed or a file came or went

## Change a patch

Each change makes updates harder, so prefer one in `crates/`. The patches know nothing about a framework: that belongs in
`web_mapper`. Commit changes to `vendor/tsrs` separately from others.

After a larger one, run tsrs's own tests in a checkout of it. `vendor/tsrs-tests.patch` has what the patches change in
those tests; update it if they need more.

```sh
cd ../tsrs && git worktree add --detach ../tsrs-test <commit in UPSTREAM> && cd ../tsrs-test
git -C ../web-ls diff --binary tsrs-upstream:vendor/tsrs main:vendor/tsrs | git apply
git apply ../web-ls/vendor/tsrs-tests.patch
cargo test -p tsrs_lsp -p tsrs_ls -p tsrs_project -p tsrs_compiler   # and the others that changed
```

## Update tsrs

```sh
git -C ../tsrs fetch origin
node tools/vendor-tsrs.mjs ../tsrs <commit>   # commits the new version to tsrs-upstream
git merge tsrs-upstream
cargo test
```

Conflicts are only where a patch and tsrs changed the same lines. Never commit anything else to `tsrs-upstream`, and do
not squash or rebase its merges: the next update would conflict everywhere.

Also compare `rust-toolchain.toml`, `mimalloc-safe` in `Cargo.toml` and `NOTICE` with the ones in `vendor/tsrs`, and
`crates/web_ls/tests/integration/lsptestutil.rs` with the file of the same name in `crates/tsrs_lsp`, which it is a copy
of.
