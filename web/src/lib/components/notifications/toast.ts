import { toast } from "svelte-sonner";
import NotificationToast from "./NotificationToast.svelte";
import { notificationToasts } from "./toastPreference.svelte";
import type { NotificationSummary } from "./types";

export const showNotificationToast = (
	notification: NotificationSummary
): string | number | undefined => {
	if (!notificationToasts.enabled) return;
	return toast.custom(NotificationToast, { componentProps: { notification } });
};
