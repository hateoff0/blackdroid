import { createRouter, createWebHashHistory } from "vue-router";
import InstancesView from "@/views/InstancesView.vue";
import ImagesView from "@/views/ImagesView.vue";
import RuntimeView from "@/views/RuntimeView.vue";
import SettingsView from "@/views/SettingsView.vue";

export const router = createRouter({
  // Hash history: the launcher has no HTTP server to rewrite deep links.
  history: createWebHashHistory(),
  routes: [
    { path: "/", redirect: "/instances" },
    { path: "/instances", name: "instances", component: InstancesView },
    { path: "/images", name: "images", component: ImagesView },
    { path: "/runtime", name: "runtime", component: RuntimeView },
    { path: "/settings", name: "settings", component: SettingsView },
  ],
});
