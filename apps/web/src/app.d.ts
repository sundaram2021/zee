declare module "*.svelte" {
  import type { Component } from "svelte";
  const component: Component;
  export default component;
}

interface Window {
  __ZEE_WS__?: string;
}
