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
- No `keyof` of the global interface for Angular selectors, which has hundreds of names with the packages. Looking each
  name up with `__VLS_Angular extends { [P in N]: infer V }` keeps the time of an edit; `__VLS_Angular[N & keyof
  __VLS_Angular]` took it from 8 to 61 ms in ng-matero (Angular Material), and in an application of 996 components the
  checker gave up with "Excessive complexity" (2859).
- No list of all classes in that interface. For the inputs of a base class, each class has a global interface with its
  name. With all of these listed in `__VLS_Angular`, too, every edit took longer, whatever the template: 1.8 ms in
  ng-matero, 5 ms in openMF web-app. Instead, the file of a class that extends one of another file declares that name
  again, empty, so that it always exists.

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

The same for selectors of more than one part and inherited inputs and outputs, measured later, with more load on the
server (15 to 30 on 20 threads):

| project | before | after | memory |
| --- | --- | --- | --- |
| realworld | 3.7 / 3.5 / 3.7 | 3.4 / 3.2 / 3.9 | 102 → 109 MB |
| jira-clone (NG-ZORRO) | 3.8 / 3.7 / 4.1 | 4.8 / 4.9 / 5.5 | 171 → 174 MB |
| ng-matero (Material) | 6.3 / 4.8 / 4.2 | 7.0 / 5.9 / 4.9 | 188 → 198 MB |
| dspace-angular | 14.2 / 32.5 / 23.9 | 16.2 / 30.4 / 35.7 | 366 → 400 MB |
| openMF web-app (Material) | 25.1 / 31.4 / 22.2 | 23.1 / 28.5 / 40.1 | 669 → 715 MB |

With eight rounds and the fastest edits of each template, an edit takes 0.6 ms longer in jira-clone (2.8 → 3.4) and
0.8 ms in ng-matero (3.1 → 3.9).

## Measured and rejected (do not redo)

- The user-interactive quality of service class for the server's threads: no difference with any pause.
- No `ComponentPublicInstance` in the context of Vue templates that use no `$` name: p90 -8%, median unchanged, and
  `$attrs` and the like are no longer completed from a part of the name.
- Looking at the next base class of an Angular class only if the first has no such input, in the types: no faster. Nor
  is an interface of its own for the list of classes.
