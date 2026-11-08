import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";

function boot() {
  return mount(App, {
    target: document.getElementById("app")!,
  });
}

// ?mock:浏览器手感验证装置,假 IPC 先于应用挂载
if (location.search.includes("mock")) import("./mock").then(boot);
else boot();
