//! Files as they are while being written.

use tsrs_core::ScriptKind;
use web_mapper::{Options, generate};

/// Of a template that is open.
const ALL: Options = Options(!Options::CLOSED.0);

/// Every mapped range must be in both texts, and copied text must be the same in both.
fn check(file_name: &str, source: &str) {
    // Angular templates depend on the options.
    for options in [Options(0), ALL] {
        let output = generate(file_name, source, options).unwrap();
        let map = output.code.span_map();
        assert_eq!(map.validate(&output.code.text, source).map(|e| e.error()), None, "{source}");
    }
}

/// Checks the source cut off at each place, from both sides, and without each of its characters.
fn each_part(source: &str, check: impl Fn(&str)) {
    check(source);
    for (i, c) in source.char_indices() {
        check(&source[..i]);
        check(&source[i..]);
        check(&format!("{}{}", &source[..i], &source[i + c.len_utf8()..]));
    }
}

fn check_parts(file_name: &str, source: &str) {
    each_part(source, |source| check(file_name, source));
}

#[test]
fn vue() {
    check_parts(
        "/p/Test.vue",
        "<script setup lang=\"ts\">\nimport A from './A.vue'\nconst { a, b: [c] } = f()\nconst props = \
        defineProps<{ x?: string }>()\n</script>\n<template>\n  <A v-for=\"(i, k) in list\" :key=\"i.é\" v-if=\"a\" \
        @click=\"c = $event; del({ a })\" v-model:my-title.trim=\"b\"><template #x=\"{ y = a }\">{{ y | }}</template>\
        </A>\n  <p v-else :class=\"[a, `${c}`]\" class='k\"' :b>{{ x => x + a }}</p>\n</template>\n<style>\na { color: \
        v-bind(c); b: v-bind('a.b') }\n</style>\n",
    );
}

#[test]
fn vue_options() {
    check_parts(
        "/p/Test.vue",
        "<script>\nexport default { [a]: 1, ['b']: 2, components: { [c]: 1, D }, filters: { [e]: 1 } }\n</script>\n\
        <template><D>{{ f | g }}</D></template>\n",
    );
}

#[test]
fn vue_events() {
    each_part(
        "<script setup lang=\"ts\">\nimport { A, type B as C } from './a'\ninterface D extends C { [e]: [] }\n\
        defineEmits<A & D>()\ndefineEmits({ [f]: null, 'g': null })\n</script>\n",
        |source| {
            web_mapper::events(source, true);
        },
    );
}

#[test]
fn svelte() {
    check_parts(
        "/p/Test.svelte",
        "<script module>export const q = 1</script>\n<script lang=\"ts\" generics=\"T\">\nimport A from './A.svelte'\n\
        let { a = $bindable(1), ...rest }: { a: T } = $props()\nexport let c = 1, d;\n$: e = $c + 1\n</script>\n\
        <!-- é -->{#if a}<p class=\"a {b} c\" on:click|once={() => d++} {...rest} {c} bind:this={el}>é {a}</p>\n\
        {:else if $c}{@const x = 1}{:else}<A.B bind:c let:item={i} style:color=\"r\">{#snippet s(x, y = 1)}{x}\
        {/snippet}</A.B>{/if}\n{#each [1] as { x }, i (x.k)}{@html `${x}`}{:else}<br>{/each}{#await p then v}{v}\
        {:catch e}{e}{/await}\n{#key a}<svelte:window onkeydown='{f}' />{/key}{@render s?.(a)}\n",
    );
}

#[test]
fn astro() {
    check_parts(
        "/p/Test.astro",
        "---\nimport A from './A.astro'\ninterface Props { a: string }\nconst { a } = Astro.props\nif (!a) return \
        Astro.redirect('/')\n---\n<!doctype html>\n<!-- é --><html {a} {...b} class:list={[a, { b }]} @click=\"x\" d=e \
        f=`${a}`>\n<br><img src=\"a\"> it's } > {a && <A client:load b={<b>'</b>}>é</A><i />} {/* c */}{// d\n}\
        {[1].map((x) => { return <li>{x < 2}</li> })}<style>a { b: c }</style><script>if (a < b) {}</script></html>\n",
    );
}

#[test]
fn angular() {
    check_parts(
        "/p/a.component.html",
        "<!-- é --><p *ngIf=\"a | async as b; else c\" [x]=\"{ a: (b | date: 'é') }\" (keyup.enter)=\"d = $event; \
        f()\" #r>{{ a ? b : c | slice: 0:(e | x) }}</p>\n<ng-template #c let-i=\"index\"><li *ngFor=\"let q of qs; \
        trackBy: t; index as i\" title=\"a {{ q }} b\" [(m)]=\"n\">{{ i }}</li></ng-template>\n@if (a; as z) { {{ z }} \
        } @else if (b) { x@y.z } @else { <br> }\n@for (u of us; track u.id; let k = $index, l = $last) { {{ k }} } \
        @empty { 0 }\n@switch (s) { @case (1) { a } @default { b } }\n@let v = a['x'] || b; {{ { é: [a ? b | c : d, `|${e | f: 'é\\é'}`] } | g }} @defer (when v) { {{ v }} } \
        @placeholder { }\n",
    );
    for source in [
        format!("{{{{ {}a | b{} }}}}", "(".repeat(1000), ")".repeat(1000)),
        format!("{{{{ a{} }}}}", " | b".repeat(1000)),
        format!("{{{{ {}a | b }}}}", "a ? b : ".repeat(1000)),
    ] {
        check("/p/a.component.html", &source);
    }
}

/// A string without its last quote can end with any character.
#[test]
fn angular_components() {
    let source = "import { Component } from '@angular/core'\n/* @Component({ template: `é` }) */\n\
        @Component({ selector: '表', template: '中{{ /é|[)]/.test(a) }}', styles: ['.é {}', `.b {}`] })\n\
        export class A { a = /`/ }\n\
        @Component({ templateUrl: './中.html', styles: `.文 {}` })\nexport class B {}\n\
        @Component({ template: '<p title=\"表\"></p>文' })\nexport default class C {}\n\
        @Directive({ host: { [a]: 'b', '(c)': 'd', ...h, i() {} }, inputs: [e] })\nclass D { [f] = 1; @Input() ['g'] = 2; j = import('./k') }";
    let check = |source: &str| {
        web_mapper::with_syntax_tree("/p/a", source, ".ts", ScriptKind::TS, |file| {
            web_mapper::embedded(file, u32::MAX).len() + web_mapper::referenced(file).len()
        });
        web_mapper::angular_classes("/p/a.ts", source);
        let markup = web_syntax::angular::inline(source).markup(source);
        assert_eq!(markup.len(), source.len(), "{source}");
    };
    for (i, c) in source.char_indices() {
        check(&source[..i]);
        check(&source[i..]);
        check(&format!("{}{}", &source[..i], &source[i + c.len_utf8()..]));
        // A line that is still being written: without what follows in it.
        check(&format!("{}\n{}", &source[..i], &source[i + c.len_utf8()..]));
    }
}

/// An unfinished condition is not taken for the parameter of an arrow function, and the code after it is read as before.
#[test]
fn names_in_unfinished_conditions() {
    for template in [
        "<button [disabled]=\"ready?\">{{ ready }}</button>",
        "<button [a]=\"b ? : row => [{ c: d(row) }]\" [disabled]=\"ready\"></button>",
    ] {
        let code = generate("/p/a.component.html", template, ALL).unwrap().code.text;
        let is_check = |line: &&str| line.starts_with("__VLS_accept") && line.contains("ready");
        let check = code.lines().rfind(is_check).unwrap();
        assert!(check.contains("( this.ready"), "{check}");
    }
}
