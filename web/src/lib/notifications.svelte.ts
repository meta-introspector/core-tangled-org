import { getContext } from "svelte";
import { createBobbinClient } from "$lib/api/client";
import { createDeliberiClient } from "$lib/api/deliberi";
import {
	getUnreadCount,
	hydrateNotifications,
	listNotifications,
	markEntityNotificationsRead,
	type NotificationItem
} from "$lib/api/notifications";
import type { NotificationSummary } from "$lib/components/notifications/types";
import type { Auth } from "$lib/auth.svelte";

export const NOTIFICATIONS_KEY = Symbol("notifications");

export interface NotificationsPreview {
	notifications: NotificationSummary[];
	totalUnread: number;
}

export interface Notifications {
	markEntityVisited(entityUri: string): Promise<void>;
	/** latest rows plus the account-wide unread count, null when signed out
	 * or deliberi is unconfigured */
	preview(limit: number): Promise<NotificationsPreview | null>;
}

export const createNotifications = (
	auth: Auth,
	deliberiUrl: string | undefined,
	bobbinUrl: string
): Notifications => {
	const markEntityVisited = async (entityUri: string): Promise<void> => {
		// yield first so the call lands outside the $effect that invoked it
		await Promise.resolve();
		const agent = auth.agent;
		if (!agent || !deliberiUrl) return;
		const deliberi = createDeliberiClient({ deliberiUrl, agent });
		await markEntityNotificationsRead(deliberi, entityUri).catch(() => {});
	};

	const preview = async (limit: number): Promise<NotificationsPreview | null> => {
		const did = auth.currentDid;
		if (!did || !deliberiUrl) return null;
		const agent =
			auth.agent ?? (await auth.agentFor(did, { relogin: false }).catch(() => null));
		if (!agent) return null;
		const deliberi = createDeliberiClient({ deliberiUrl, agent });
		const hydrate = (items: NotificationItem[]): Promise<NotificationSummary[]> =>
			hydrateNotifications(createBobbinClient({ serviceUrl: bobbinUrl }), items);
		const [countResult, listResult] = await Promise.all([
			getUnreadCount(deliberi),
			listNotifications(deliberi, { limit }).then((r) => hydrate(r.notifications))
		]);
		return { notifications: listResult, totalUnread: countResult.count };
	};

	return { markEntityVisited, preview };
};

export const getNotifications = () => getContext<Notifications>(NOTIFICATIONS_KEY);
