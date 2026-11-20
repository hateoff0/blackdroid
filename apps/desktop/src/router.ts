import { createRouter, createWebHashHistory } from "vue-router";
import DoctorView from "@/views/DoctorView.vue";
import ImagesView from "@/views/ImagesView.vue";
import InstanceView from "@/views/InstanceView.vue";
import InstancesView from "@/views/InstancesView.vue";
import RuntimeView from "@/views/RuntimeView.vue";
import SettingsView from "@/views/SettingsView.vue";

export const router = createRouter({
  // Hash history: the launcher has no HTTP server to rewrite deep links.
  history: createWebHashHistory(),
  routes: [
    { path: "/", redirect: "/instances" },
    { path: "/instances", name: "instances", component: InstancesView },
    { path: "/instances/:id", name: "instance", component: InstanceView },
    { path: "/images", name: "images", component: ImagesView },
    { path: "/runtime", name: "runtime", component: RuntimeView },
    { path: "/doctor", name: "doctor", component: DoctorView },
    { path: "/settings", name: "settings", component: SettingsView },
    { path: "/:pathMatch(.*)*", redirect: "/instances" },
  ],
});
