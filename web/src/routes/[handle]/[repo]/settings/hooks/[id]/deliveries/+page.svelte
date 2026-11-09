<script lang="ts">
	import Skeleton from "#lib/components/ui/Skeleton.svelte";
	import { sampleDeliveries } from "#routes/[handle]/[repo]/settings/hooks/[id]/deliveries/Deliveries.samples.ts";
	import { createAction, createLoad } from "#lib/action.svelte.ts";
	import { serviceUrlFor } from "#lib/api/_request.ts";
	import { spindleTargetOf } from "#lib/api/spindlewrite.ts";
	import {
		listWebhookDeliveries,
		retryWebhookDelivery,
		type Delivery
	} from "#lib/api/webhooks.ts";
	import { agentActingAs } from "#lib/api/actAs.ts";
	import { getAuth } from "#lib/auth.svelte.ts";
	import Button from "#lib/components/ui/Button.svelte";
	import ErrorAlert from "#lib/components/ui/Error.svelte";
	import Tag from "#lib/components/ui/Tag.svelte";
	import TimeAgo from "#lib/components/ui/TimeAgo.svelte";
	import DrillDown from "#lib/components/settings/DrillDown.svelte";
	import SettingsEmpty from "#lib/components/settings/SettingsEmpty.svelte";
	import SettingsList from "#lib/components/settings/SettingsList.svelte";

	let { data } = $props();

	const auth = getAuth();
	const repo = $derived(data.repo);
	const back = $derived(`/${repo.ownerHandle}/${repo.name}/settings/hooks`);
	const spindle = $derived(repo.spindle ? new URL(serviceUrlFor(repo.spindle)) : null);
	const target = $derived(spindleTargetOf(repo));

	const deliveries = createLoad(async (): Promise<Delivery[]> => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent) throw new Error("Sign in to inspect webhook deliveries.");
		if (!spindle) throw new Error("This repository has no spindle configured.");
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		return listWebhookDeliveries(agent, spindle, target, [data.id]);
	});

	type RetryState = "retrying" | "queued";
	let retries = $state<Record<string, RetryState>>({});
	const retry = createAction(async (deliveryId: string) => {
		const agent = await agentActingAs(auth.agent, data.actAs);
		if (!agent) throw new Error("Sign in to retry this delivery.");
		if (!spindle) throw new Error("This repository has no spindle configured.");
		if (!target) throw new Error("This repository has no DID on its spindle yet.");
		if (retries[deliveryId]) return;
		retries[deliveryId] = "retrying";
		try {
			await retryWebhookDelivery(agent, spindle, target, data.id, deliveryId);
			retries[deliveryId] = "queued";
		} catch (cause) {
			delete retries[deliveryId];
			throw cause;
		}
	});

	const body = (value?: string) => {
		if (!value) return "";
		try {
			return JSON.stringify(JSON.parse(value), null, 2);
		} catch {
			return value;
		}
	};
</script>

<DrillDown
	backLabel="Hooks"
	backHref={back}
	title="Webhook deliveries"
	description="Delivery attempts are retained by the repository's spindle."
>
	<ErrorAlert label={deliveries.error ?? retry.error} />

	<Skeleton
		id={`webhook-deliveries:${data.id}`}
		data={deliveries.data}
		error={deliveries.error}
		empty={deliveries.data?.length === 0}
		sample={sampleDeliveries}
	>
		{#snippet children(list: Delivery[])}
			<div class="flex justify-end">
				<Button loading={deliveries.refreshing} onclick={() => deliveries.refresh()}
					>Refresh deliveries</Button
				>
			</div>
			<SettingsList padding="small">
				{#each list as delivery (delivery.id)}
					<details
						data-testid="delivery"
						data-event={delivery.event}
						data-success={delivery.success}
						data-code={delivery.responseCode}
						class="group w-full"
					>
						<!-- the delivery id goes into support tickets, so a drag across it selects it
						     instead of toggling the delivery -->
						<summary
							class="flex cursor-pointer list-none flex-wrap items-center gap-2 text-foreground-default"
							onclick={(event) => {
								if (getSelection()?.toString()) event.preventDefault();
							}}
						>
							<Tag
								class="select-none"
								color={delivery.success ? "success" : "danger"}
							>
								{delivery.responseCode ?? (delivery.success ? "Success" : "Failed")}
							</Tag>
							<span class="typography-monospace-regular">{delivery.event}</span>
							<span
								class="min-w-0 flex-1 truncate typography-monospace-regular text-foreground-muted select-text"
							>
								{delivery.id}
							</span>
							<TimeAgo value={delivery.createdAt} variant="full" />
						</summary>

						<div class="mt-4 flex flex-col gap-4" skullet-ignore>
							<div class="flex flex-col gap-1">
								<span class="typography-paragraph-small text-foreground-muted"
									>Payload URL</span
								>
								<code
									class="typography-monospace-regular break-all text-foreground-default"
								>
									{delivery.url}
								</code>
							</div>
							{#if delivery.requestBody}
								<div class="flex flex-col gap-1">
									<span class="typography-paragraph-small text-foreground-muted"
										>Request body</span
									>
									<pre
										class="max-h-80 overflow-auto rounded-md bg-background-inset p-3 typography-monospace-regular whitespace-pre-wrap text-foreground-default">{body(
											delivery.requestBody
										)}</pre>
								</div>
							{/if}
							{#if delivery.responseBody}
								<div class="flex flex-col gap-1">
									<span class="typography-paragraph-small text-foreground-muted"
										>Response body</span
									>
									<pre
										class="max-h-80 overflow-auto rounded-md bg-background-inset p-3 typography-monospace-regular whitespace-pre-wrap text-foreground-default">{body(
											delivery.responseBody
										)}</pre>
								</div>
							{/if}
							<div>
								<Button
									disabled={retries[delivery.id] !== undefined}
									loading={retries[delivery.id] === "retrying"}
									onclick={() => retry.run(delivery.id)}
								>
									{retries[delivery.id] === "queued" ? "Retry queued" : "Retry"}
								</Button>
							</div>
						</div>
					</details>
				{/each}
			</SettingsList>
		{/snippet}
		{#snippet emptyMessage()}
			<SettingsEmpty message="No deliveries yet" />
		{/snippet}
		{#snippet errorMessage()}
			<SettingsEmpty message="Couldn't load webhook deliveries" />
		{/snippet}
	</Skeleton>
</DrillDown>
