declare module "*.wasm?module" {
  const value: WebAssembly.Module;
  export default value;
}

declare module "*.woff" {
  const value: ArrayBuffer;
  export default value;
}

declare module "*.otf" {
  const value: ArrayBuffer;
  export default value;
}

declare module "*.svg" {
  const value: string;
  export default value;
}
