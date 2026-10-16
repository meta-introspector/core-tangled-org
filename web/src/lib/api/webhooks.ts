import { ok } from "@atcute/client";
import type { Nsid } from "@atcute/lexicons/syntax";
import type { OAuthUserAgent } from "@atcute/oauth-browser-client";
import { spindleXrpc, type SpindleTarget } from "#lib/api/spindlewrite.ts";
import { serviceDidForHost } from "#lib/auth/agent.ts";
import type { Permission } from "#lib/auth/scopes.ts";
import { mainSchema as createWebhookSchema } from "#lib/api/lexicons/types/org/tangled/temp/webhook/createWebhook.ts";
import { mainSchema as deleteWebhookSchema } from "#lib/api/lexicons/types/org/tangled/temp/webhook/deleteWebhook.ts";
import {
	mainSchema as getDeliveriesSchema,
	type Delivery
} from "#lib/api/lexicons/types/org/tangled/temp/webhook/getDeliveriesForWebhooks.ts";
import {
	mainSchema as listWebhooksSchema,
	type Webhook
} from "#lib/api/lexicons/types/org/tangled/temp/webhook/listWebhooks.ts";
import { mainSchema as retryDeliverySchema } from "#lib/api/lexicons/types/org/tangled/temp/webhook/retryDelivery.ts";
import { mainSchema as toggleWebhookSchema } from "#lib/api/lexicons/types/org/tangled/temp/webhook/toggleWebhook.ts";
import { mainSchema as updateWebhookSchema } from "#lib/api/lexicons/types/org/tangled/temp/webhook/updateWebhook.ts";
import { didOf } from "#lib/api/syntax.ts";

export type { Delivery, Webhook };

export const WEBHOOK_EVENTS = [
	{ id: "push", label: "Push events" },
	{ id: "repository:renamed", label: "Repository renamed" },
	{ id: "pull_request:created", label: "Pull request opened" },
	{ id: "pull_request:resubmitted", label: "Pull request resubmitted" },
	{ id: "pull_request:merged", label: "Pull request merged" },
	{ id: "pull_request:closed", label: "Pull request closed" },
	{ id: "pull_request:reopened", label: "Pull request reopened" }
] as const;

export type WebhookEvent = (typeof WEBHOOK_EVENTS)[number]["id"];
export type WebhookEventSelection = Record<WebhookEvent, boolean>;
export type WebhookActivation = "active" | "inactive";

export const webhookActivation = (active: boolean): WebhookActivation =>
	active ? "active" : "inactive";
export const webhookIsActive = (activation: WebhookActivation): boolean => activation === "active";

const WEBHOOK_METHODS = [
	createWebhookSchema.nsid,
	deleteWebhookSchema.nsid,
	getDeliveriesSchema.nsid,
	listWebhooksSchema.nsid,
	retryDeliverySchema.nsid,
	toggleWebhookSchema.nsid,
	updateWebhookSchema.nsid
] as const;

export const webhookPermissions = (spindle: URL): readonly Permission[] => {
	const aud = didOf(serviceDidForHost(spindle.host));
	return WEBHOOK_METHODS.map((lxm) => ({ resource: "rpc", lxm: lxm as Nsid, aud }));
};

export const webhookEventSelection = (
	events: readonly string[] = ["push"]
): WebhookEventSelection =>
	Object.fromEntries(
		WEBHOOK_EVENTS.map(({ id }) => [id, events.includes(id)])
	) as WebhookEventSelection;

export const selectedWebhookEvents = (selection: WebhookEventSelection): WebhookEvent[] =>
	WEBHOOK_EVENTS.flatMap(({ id }) => (selection[id] ? [id] : []));

export const isWebhookUrl = (value: string): boolean => {
	try {
		return ["http:", "https:"].includes(new URL(value.trim()).protocol);
	} catch {
		return false;
	}
};

type GenericUri = `${string}:${string}`;

const url = (value: string): GenericUri => {
	const normalized = value.trim();
	if (!isWebhookUrl(normalized)) throw new Error("Webhook URL must use HTTP or HTTPS.");
	return normalized as GenericUri;
};

export const listWebhooks = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget
): Promise<Webhook[]> => {
	const { webhooks } = await ok(
		(await spindleXrpc(agent, spindle, target)).call(listWebhooksSchema, {
			params: { repoDid: target.repoDid }
		})
	);
	return webhooks ?? [];
};

export interface CreateWebhook {
	url: string;
	events: WebhookEvent[];
	secret?: string;
	active?: boolean;
}

export const createWebhook = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	webhook: CreateWebhook
): Promise<number> => {
	const { id } = await ok(
		(await spindleXrpc(agent, spindle, target)).call(createWebhookSchema, {
			input: { ...webhook, repoDid: target.repoDid, url: url(webhook.url) }
		})
	);
	return id;
};

export interface UpdateWebhook {
	url?: string;
	events?: WebhookEvent[];
	secret?: string;
	active?: boolean;
}

export const updateWebhook = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	id: number,
	webhook: UpdateWebhook
): Promise<void> => {
	const { url: webhookUrl, ...changes } = webhook;
	await ok(
		(await spindleXrpc(agent, spindle, target)).call(updateWebhookSchema, {
			input: {
				...changes,
				repoDid: target.repoDid,
				id,
				...(webhookUrl === undefined ? {} : { url: url(webhookUrl) })
			}
		})
	);
};

export const deleteWebhook = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	id: number
): Promise<void> => {
	await ok(
		(await spindleXrpc(agent, spindle, target)).call(deleteWebhookSchema, {
			input: { repoDid: target.repoDid, id }
		})
	);
};

export const toggleWebhook = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	id: number
): Promise<boolean> => {
	const { active } = await ok(
		(await spindleXrpc(agent, spindle, target)).call(toggleWebhookSchema, {
			input: { repoDid: target.repoDid, id }
		})
	);
	return active;
};

export const listWebhookDeliveries = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	ids: number[],
	limit = 100
): Promise<Delivery[]> => {
	const { deliveries } = await ok(
		(await spindleXrpc(agent, spindle, target)).call(getDeliveriesSchema, {
			params: { repoDid: target.repoDid, ids, limit }
		})
	);
	return deliveries ?? [];
};

export const retryWebhookDelivery = async (
	agent: OAuthUserAgent,
	spindle: URL,
	target: SpindleTarget,
	webhookId: number,
	deliveryId: string
): Promise<void> => {
	await ok(
		(await spindleXrpc(agent, spindle, target)).call(retryDeliverySchema, {
			input: { repoDid: target.repoDid, webhookId, deliveryId }
		})
	);
};
