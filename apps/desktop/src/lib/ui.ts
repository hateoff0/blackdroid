import { ref } from "vue";

/// Shared modal state: the create dialog is global, so toolbar, palette and
/// shortcuts all open the same one.
export const createOpen = ref(false);
