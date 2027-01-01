# web-ls: re-analysis after an edit

Target: under 5 ms from an edit of a stylesheet, template or component to its diagnostics.

Measured on an Apple M4 with `web-ls` at d100682: the median of 16 edits for each file, machine idle, the auto-import
index already built. Two rounds.

| files | median | files under 5 ms |
| --- | --- | --- |
| CSS (9) | 0.2 ms | 100% |
| Astro, astro-paper (32) | 1.4 / 2.4 ms | 100% |
| Angular templates, angular-realworld-example-app (11) | 2.9 / 2.8 ms | 100% |
| Vue, vitesse (10) | 3.5 / 3.8 ms | 90% / 60% |
| Svelte, bits-ui (61 of 229) | 4.1 / 4.1 ms | 95% |
| Vue, reka-ui (60 of 772) | 5.7 / 5.4 ms | 48% |

**The target is not met for the source of the reka-ui component library** (p90 11.4 / 11.7 ms, max 16 ms). In
`Label.vue`, 56M of the 74M instructions of an edit infer the type of the `Primitive` it imports, a `defineComponent`
call in the library's own source. A `.ts` file that uses it pays the same. An application gets such types from
declaration files. Going lower needs a checker that keeps inferred types from one edit to the next, which the Go
implementation does not do either.

## How to measure

- Edit once and wait for a few seconds first. The first edit starts building the auto-import index, each further edit
  cancels and restarts that, and the two compete for the cores: times double.
- Edit without pauses. After 30 ms or more without work the cores clock down, and the same work takes longer (reka-ui:
  30 to 50 ms after 200 ms). This is what a user sees, but says nothing about the code.
- To compare variants of generated code, save them as `.ts` files in the project and count instructions for each edit.

## What helped

- No undeclared names in generated code. The checker compares each to every global name to suggest a similar one, even
  if the problem is not shown: Angular templates went from 14 to 4 ms.
- Only the helper types that a component uses: 15M of 52M instructions in a small Svelte component.
- No `keyof` of the global interface for Angular selectors, which has hundreds of names with the packages.
  `__VLS_Angular[N & keyof __VLS_Angular]` took an edit from 8 to 61 ms in ng-matero (Angular Material), and in an
  application of 996 components the checker gave up with "Excessive complexity" (2859). Each name is looked up in
  `__VLS_Angular & { [name: string]: never }`. With `__VLS_Angular extends { [P in N]: infer V }` the checker went
  through the whole interface once for each check, because `N` can be any string where the type is declared: 8M
  instructions of an edit in NiFi.
- The helper types of Angular templates are declared once for each copy of `@angular/core`, as `__VLS_Types` in that
  module. Each template had those that it uses, and an edit checks a file as a whole: 8 % of an edit in NiFi and 18 % in
  paperless-ngx. Global types cost the same, but with two copies of `@angular/core` in a program one got the
  `InputSignal` of the other. Where the module is not in a known place, or `paths` can lead to another, each template
  still has its own. So it does for the functions, for the type of its class, and for `@angular/common`, which
  `@angular/core` cannot import with pnpm.
- These types are written as `__VLS_Types.__VLS_Or`. With `import __VLS_Or = __VLS_Types.__VLS_Or` the checker keeps what
  it made under the name of the alias, too, and makes it again: 4M instructions of an edit in paperless-ngx.
- Calls that infer type parameters should have no problem, although it is not shown: the checker writes its message after
  every edit, 10M instructions in NiFi.
- `Exclude` of a type that refers to itself can overflow the stack. To simplify `T extends U ? never : T`, the checker
  compares `T` with `U`, which here needs the same for the next `T`. TypeScript reports 2589 instead. `never : T & string`
  is not simplified.
- No list of all classes in that interface. For the inputs of a base class, each class has a global interface with its
  name. With all of these listed in `__VLS_Angular`, too, every edit took longer, whatever the template: 1.8 ms in
  ng-matero, 5 ms in openMF web-app. Instead, the file of a class that extends one of another file declares that name
  again, empty, so that it always exists.
- A template that is not open is translated as if it were empty (`Options::CLOSED`): no other file imports it, so its
  contents only matter for its own problems and for the uses of a name. Translating and parsing all of them was 36% of
  the instructions for opening NiFi (282 templates) and 44% for Artemis (973). In exchange, the full
  translation replaces the empty one when a template is opened later, which takes a new checker like an edit does: about
  14 ms longer in NiFi and 30 ms in Artemis than with all templates translated at the start. And the first request for
  references, a rename or the like translates all of the others. `asks_for_closed_files` lists the requests that do not
  need them, so one that is missing there is only slower, never wrong.
- For that, a template has the same imports whatever is in it, in the same order, or the whole program is built again
  when it is opened: with eight open, NiFi took 1.6 times as many instructions as with all templates translated at the start.
  `import type * as X` keeps them the same, too, but the checker goes through all exports of the module after every edit:
  4M instructions.
- Names of the component are only looked for in the expressions of an Angular template. That needs a syntax tree, and it
  was one of all the generated code, which is then read again with the names changed. The helper types and those of each
  element are most of that code and have no such names, so they are left out of the first tree. Only types and whole
  statements can be: without `__VLS_accept`, `(ready?)` was the parameter of an arrow function, and without
  `const … =` the parser went on elsewhere after a mistake. Names after it were then not found.

Instructions to open eight components and their templates, for each edit of a template after that, and the memory once
they are open, with the element names in a set and the helper types that are used found in one pass, too:

| | open | edit | memory |
| --- | --- | --- | --- |
| NiFi | 4,627M → 3,836M | 85.1M → 80.2M | 262 → 242 MB |
| paperless-ngx | 2,487M → 2,021M | 60.5M → 57.3M | 140 → 131 MB |
| Artemis | 22,079M → 18,144M | 178.8M → 171.0M | 1,071 → 1,003 MB |

Checking the inputs and outputs of packages, before and after: the median of an edit in ms, in three alternating rounds
on a shared Linux server, for up to 40 templates of each project, and the memory after them.

| project | before | after | memory |
| --- | --- | --- | --- |
| realworld | 2.2 / 2.2 / 2.0 | 2.5 / 2.6 / 2.6 | 103 → 104 MB |
| jira-clone (NG-ZORRO) | 2.3 / 2.6 / 3.7 | 2.9 / 2.5 / 3.3 | 162 → 173 MB |
| ng-matero (Material) | 3.0 / 3.2 / 3.0 | 4.1 / 3.4 / 3.2 | 181 → 191 MB |
| dspace-angular | 12.2 / 14.2 / 13.4 | 10.5 / 12.7 / 11.4 | 360 → 377 MB |
| openMF web-app (Material) | 17.4 / 16.5 / 17.9 | 16.4 / 15.7 / 15.5 | 633 → 679 MB |

Most of the memory is there after the start: every template has the helper types, and a package's types get a generated
file for the components in them.

Checking attributes without brackets, before and after, measured the same way, while other work kept the server busy
(load 8 to 24 on 20 threads). The rounds differ more than the two versions:

| project | before | after | memory |
| --- | --- | --- | --- |
| realworld | 3.0 / 8.7 / 3.6 | 3.1 / 5.7 / 7.8 | 110 → 109 MB |
| jira-clone (NG-ZORRO) | 9.9 / 4.5 / 4.3 | 6.8 / 3.5 / 3.3 | 175 → 177 MB |
| ng-matero (Material) | 5.0 / 4.5 / 3.6 | 5.3 / 3.3 / 3.7 | 200 → 201 MB |
| dspace-angular | 12.0 / 13.5 / 15.8 | 12.1 / 12.2 / 13.1 | 374 → 384 MB |
| openMF web-app (Material) | 20.3 / 18.2 / 17.4 | 21.3 / 18.2 / 17.4 | 692 → 730 MB |

The same for selectors of more than one part and inherited inputs and outputs, in four rounds:

| project | before | after | memory |
| --- | --- | --- | --- |
| realworld | 2.6 / 2.7 / 2.6 / 3.0 | 3.0 / 2.9 / 3.0 / 3.5 | 109 → 111 MB |
| jira-clone (NG-ZORRO) | 3.2 / 3.4 / 3.6 / 4.7 | 5.1 / 4.1 / 4.2 / 3.3 | 170 → 179 MB |
| ng-matero (Material) | 3.6 / 3.4 / 5.6 / 3.2 | 4.8 / 5.4 / 5.4 / 4.0 | 197 → 205 MB |
| dspace-angular | 11.0 / 12.0 / 14.4 / 11.8 | 12.0 / 12.1 / 12.9 / 12.3 | 376 → 396 MB |
| openMF web-app (Material) | 16.3 / 16.3 / 16.6 / 18.4 | 17.9 / 18.0 / 17.9 / 18.7 | 691 → 742 MB |

## Measured and rejected (do not redo)

- The user-interactive quality of service class for the server's threads: no difference with any pause.
- No `ComponentPublicInstance` in the context of Vue templates that use no `$` name: p90 -8%, median unchanged, and
  `$attrs` and the like are no longer completed from a part of the name.
- Looking at the next base class of an Angular class only if the first has no such input, in the types: no faster. Nor
  is an interface of its own for the list of classes.
- The scope of Angular's components in the types: each selector with the classes that the component imports, taken from
  the generated code and `ɵmod`. The type checker starts anew after every edit, so this was worked out again each time:
  ng-matero 14.8 → 19.6 ms, openMF web-app 45.2 → 61.7 ms, openproject 24.7 → 37.4 ms, and most of it was the scope and
  not the checks (1.19, 1.26 and 1.42 times with the scope alone). `angular_names.rs` works it out from the syntax trees
  and keeps it until a script changes: 1.00, 1.01 and 1.05 times, where two runs of one version differ by up to 1.05.
- `__VLS_unset` and `__VLS_Inputs` that take every attribute, so that no call that infers type parameters has a hidden
  problem: 7% fewer instructions for an edit in NiFi and none in paperless-ngx, and with the types that there are now the
  checker overflows its stack.
