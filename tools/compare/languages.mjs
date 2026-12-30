/** The language of a file name, as editors call it. */
export function languageOf(file) {
  const extension = file.split(".").pop();
  return (
    { ts: "typescript", tsx: "typescriptreact", js: "javascript", jsx: "javascriptreact" }[extension] ?? extension
  );
}
