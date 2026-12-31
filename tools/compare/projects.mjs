/** Projects to compare the servers on: open source, small, and each at one commit. */
export const PROJECTS = {
  react: {
    repository: "https://github.com/alan2207/bulletproof-react",
    commit: "9506629ed003a561c6627735480cce4994244bb4",
    // One of several applications in the repository.
    directory: "apps/react-vite",
    server: "typescript",
    // It has one of another package manager.
    lock: "--no-lockfile",
    files: /^src\/.*\.(tsx?|css)$/,
  },
  // JavaScript with options.
  vue2: {
    repository: "https://github.com/PanJiaChen/vue-admin-template",
    commit: "4c18a3f47bdb417ad8a25f09910f848cb574dee2",
    lock: "--no-lockfile",
    files: /^src\/.*\.(vue|js)$/,
  },
  vue: {
    repository: "https://github.com/mutoe/vue3-realworld-example-app",
    commit: "741c215ef0f674f90fcb03c5493a1b3a3a7f1b03",
    files: /^src\/.*\.(vue|css)$/,
  },
  svelte: {
    repository: "https://github.com/sveltejs/realworld",
    commit: "df796708040f5200ec572b28ab7f88ecee5794dd",
    files: /^src\/.*\.(svelte|css)$/,
    // Its lock file has a key twice, and pnpm refuses that.
    lock: "--no-lockfile",
    // The configuration extends a file that this writes.
    prepare: ["svelte-kit", "sync"],
  },
  astro: {
    repository: "https://github.com/satnaing/astro-paper",
    commit: "217c4e3362aa481951a6e1cc8ebde4a468f1074c",
    files: /^src\/.*\.(astro|css)$/,
    // Writes the types of the content.
    prepare: ["astro", "sync"],
  },
  angular: {
    repository: "https://github.com/realworld-apps/angular-realworld-example-app",
    commit: "a7a19c511b0b25aab1d929a4c0fe6ba55aaeff5c",
    // It has one of another package manager.
    lock: "--no-lockfile",
    files: /^src\/app\/.*(?<!\.spec)\.(ts|html)$/,
  },
};
