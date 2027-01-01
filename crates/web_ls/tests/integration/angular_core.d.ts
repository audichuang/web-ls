// What the tests need of @angular/core 22, with the types that it has there.

declare const SIGNAL: unique symbol;
declare const WRITABLE: unique symbol;
export declare const ɵINPUT_SIGNAL_BRAND_WRITE_TYPE: unique symbol;

export type Signal<T> = (() => T) & { [SIGNAL]: unknown };
export interface WritableSignal<T> extends Signal<T> {
  [WRITABLE]: T;
  set(value: T): void;
  update(updateFn: (value: T) => T): void;
  asReadonly(): Signal<T>;
}
export declare function signal<T>(initialValue: T): WritableSignal<T>;
export declare function linkedSignal<D>(computation: () => D): WritableSignal<D>;
export declare function ɵunwrapWritableSignal<T>(value: T | { [WRITABLE]: T }): T;

interface InputOptions<T, TransformT> { alias?: string; transform?: (v: TransformT) => T }
type WithoutTransform<T> = Omit<InputOptions<T, T>, 'transform'> & { transform?: undefined };
type WithTransform<T, TransformT> = Required<Pick<InputOptions<T, TransformT>, 'transform'>> & InputOptions<T, TransformT>;
export interface InputSignalWithTransform<T, TransformT> extends Signal<T> {
  [ɵINPUT_SIGNAL_BRAND_WRITE_TYPE]: TransformT;
}
export interface InputSignal<T> extends InputSignalWithTransform<T, T> {}
export declare const input: {
  <T>(): InputSignal<T | undefined>;
  <T>(initialValue: T, opts?: WithoutTransform<T>): InputSignal<T>;
  <T>(initialValue: undefined, opts: WithoutTransform<T>): InputSignal<T | undefined>;
  <T, TransformT>(initialValue: T, opts: WithTransform<T, TransformT>): InputSignalWithTransform<T, TransformT>;
  <T, TransformT>(initialValue: undefined, opts: WithTransform<T | undefined, TransformT>): InputSignalWithTransform<T | undefined, TransformT>;
  <T>(initialValue: T, opts: WithTransform<T, unknown>): InputSignalWithTransform<T, unknown>;
  <T>(initialValue: undefined, opts: WithTransform<T | undefined, unknown>): InputSignalWithTransform<T | undefined, unknown>;
  required: {
    <T>(opts?: WithoutTransform<T>): InputSignal<T>;
    <T, TransformT>(opts: WithTransform<T, TransformT>): InputSignalWithTransform<T, TransformT>;
  };
};
type ɵUnwrapInputSignalWriteType<Field> = Field extends InputSignalWithTransform<any, infer WriteT> ? WriteT : never;
export type ɵUnwrapDirectiveSignalInputs<Dir, Fields extends keyof Dir> = { [P in Fields]: ɵUnwrapInputSignalWriteType<Dir[P]> };

export interface OutputRefSubscription { unsubscribe(): void }
export interface OutputRef<T> { subscribe(callback: (value: T) => void): OutputRefSubscription }
export declare class OutputEmitterRef<T> implements OutputRef<T> {
  subscribe(callback: (value: T) => void): OutputRefSubscription;
  emit(value: T): void;
}
export declare function output<T = void>(opts?: { alias?: string }): OutputEmitterRef<T>;
export interface EventEmitter<T> extends OutputRef<T> {
  new (isAsync?: boolean): EventEmitter<T>;
  emit(value?: T): void;
  subscribe(next?: (value: T) => void, error?: (error: any) => void, complete?: () => void): OutputRefSubscription;
  subscribe(observerOrNext?: any, error?: any, complete?: any): OutputRefSubscription;
}
export declare const EventEmitter: {
  new (isAsync?: boolean): EventEmitter<any>;
  new <T>(isAsync?: boolean): EventEmitter<T>;
  readonly prototype: EventEmitter<any>;
};

interface ModelOptions { alias?: string }
export interface ModelSignal<T> extends WritableSignal<T>, InputSignal<T>, OutputRef<T> {}
export declare const model: {
  <T>(): ModelSignal<T | undefined>;
  <T>(initialValue: T, opts?: ModelOptions): ModelSignal<T>;
  required: { <T>(opts?: ModelOptions): ModelSignal<T> };
};

export declare const Component: { (options?: any): any; new (options?: any): any };
export declare const Directive: typeof Component;
export declare const Pipe: typeof Component;
export declare const NgModule: typeof Component;
export declare const Injectable: typeof Component;
export declare const Input: typeof Component;
export declare const Output: typeof Component;
export declare const HostBinding: typeof Component;
export declare const HostListener: { (name: string, args?: string[]): any; new (name: string, args?: string[]): any };
export declare function forwardRef(fn: () => any): any;
export declare function booleanAttribute(value: unknown): boolean;
export declare function numberAttribute(value: unknown, fallbackValue?: number): number;

export interface AnimationCallbackEvent { target: Element; animationComplete: Function }
export interface PipeTransform { transform(value: any, ...args: any[]): any }
export type NgIterable<T> = Array<T> | Iterable<T>;
export interface TrackByFunction<T> { <U extends T>(index: number, item: T & U): any }
export declare class ElementRef<T = any> { nativeElement: T }
export declare class TemplateRef<C> {
  readonly elementRef: ElementRef;
  createEmbeddedView(context: C): { context: C };
}
export declare class ViewContainerRef { clear(): void }
export declare class QueryList<T> implements Iterable<T> {
  readonly length: number;
  readonly first: T;
  [Symbol.iterator]: () => Iterator<T>;
}
export interface SchemaMetadata { name: string }
export declare const CUSTOM_ELEMENTS_SCHEMA: SchemaMetadata;
export declare const NO_ERRORS_SCHEMA: SchemaMetadata;
export interface ModuleWithProviders<T> { ngModule: new (...args: any[]) => T }
export declare function ɵassertType<T>(value: unknown): asserts value is T;

type Inputs = { [key: string]: string | { alias: string | null; required: boolean; isSignal?: boolean } };
export type ɵɵDirectiveDeclaration<T, Selector extends string, ExportAs extends string[], InputMap extends Inputs, OutputMap extends { [key: string]: string }, QueryFields extends string[], NgContentSelectors extends never = never, IsStandalone extends boolean = false, HostDirectives = never> = unknown;
export type ɵɵComponentDeclaration<T, Selector extends String, ExportAs extends string[], InputMap extends Inputs, OutputMap extends { [key: string]: string }, QueryFields extends string[], NgContentSelectors extends string[], IsStandalone extends boolean = false, HostDirectives = never> = unknown;
export type ɵɵNgModuleDeclaration<T, Declarations, Imports, Exports> = unknown;
export type ɵɵPipeDeclaration<T, Name extends string | null, IsStandalone extends boolean = false> = unknown;
