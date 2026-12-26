- **`co callers` knows how a TypeScript project starts without a setting in it:** the effects of React and the listeners that
  an element of JSX names, a page that `createRoot` draws, a script that HTML or `import()` loads, a Cloudflare worker with
  its routes, and the `fetch` and `alarm` of its durable objects, as `wrangler.jsonc` names them. A listener for `abort` is
  no entry point any more: something else began that work.
- **`co-callers scripts <commit> <settings>`** writes the settings by which scip-typescript reads every script of a commit,
  not those of `tsconfig.json` alone.
