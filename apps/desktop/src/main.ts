import { createApp } from "vue";
import { createPinia } from "pinia";
import "./index.css";
import App from "./App.vue";
import { errorText } from "./api/daemon";
import { router } from "./router";
import { useToastStore } from "./stores/toasts";

const pinia = createPinia();
const app = createApp(App).use(pinia).use(router);

let reporting = false;
app.config.errorHandler = (error, _instance, info) => {
  console.error(error, info);
  if (reporting) return;
  reporting = true;
  try {
    useToastStore(pinia).push(errorText(error));
  } finally {
    reporting = false;
  }
};

app.mount("#app");
