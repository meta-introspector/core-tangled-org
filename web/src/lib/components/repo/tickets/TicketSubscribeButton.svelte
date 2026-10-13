<script lang="ts">
	import BellMinus from "$icon/bell-minus";
	import BellPlus from "$icon/bell-plus";
	import TriangleAlert from "$icon/triangle-alert";
	import { getAuth } from "$lib/auth.svelte";
	import { createBobbinClient } from "$lib/api/client";
	import {
		deleteSubscription,
		ensureEntitySubscription,
		getSubscriptionRkey
	} from "$lib/api/graph";
	import Button from "$lib/components/ui/Button.svelte";
	import ToggleFaces from "$lib/components/ui/ToggleFaces.svelte";
	import Tooltip from "$lib/components/ui/Tooltip.svelte";

	interface Props {
		entityUri: string;
		bobbinUrl?: string;
	}

	let { entityUri, bobbinUrl }: Props = $props();

	const auth = getAuth();

	let subscribed = $state(false);
	let known = $state(false);
	let toggling = $state(false);
	let subRkey = $state<string | null>(null);
	let error = $state<string | null>(null);

	$effect(() => {
		const did = auth.currentDid;
		if (!bobbinUrl || !did) {
			subscribed = false;
			subRkey = null;
			known = true;
			return;
		}
		let cancelled = false;
		known = false;
		error = null;
		getSubscriptionRkey(createBobbinClient({ serviceUrl: bobbinUrl }), did, entityUri)
			.then((rkey) => {
				if (cancelled) return;
				subRkey = rkey;
				subscribed = !!rkey;
				known = true;
			})
			.catch(() => {
				if (!cancelled) error = "Could not load subscription state";
			});
		return () => {
			cancelled = true;
		};
	});

	$effect(() => {
		if (!error) return;
		const timer = setTimeout(() => {
			error = null;
		}, 2000);
		return () => clearTimeout(timer);
	});

	const toggle = async () => {
		const agent = auth.agent;
		const did = auth.currentDid;
		if (!agent || !did || !bobbinUrl || !known || toggling) return;
		const wasSubscribed = subscribed;
		const wasRkey = subRkey;
		error = null;
		toggling = true;
		subscribed = !wasSubscribed;
		try {
			if (wasSubscribed && wasRkey) {
				await deleteSubscription(agent, wasRkey);
				subRkey = null;
			} else {
				subRkey = await ensureEntitySubscription(
					agent,
					createBobbinClient({ serviceUrl: bobbinUrl }),
					did,
					entityUri
				);
			}
		} catch {
			subscribed = wasSubscribed;
			subRkey = wasRkey;
			error = "Failed to update subscription";
		} finally {
			toggling = false;
		}
	};
</script>

<Tooltip content={error ?? ""} disabled={!error}>
	<Button
		data-subscribed={subscribed}
		variant={error ? "danger" : "default"}
		class="max-sm:w-8 max-sm:min-w-0 max-sm:px-0"
		disabled={!known && !error}
		aria-busy={toggling}
		onclick={toggle}
	>
		<ToggleFaces
			on={subscribed}
			failed={Boolean(error)}
			size="regular"
			offLabel="Subscribe"
			onLabel="Unsubscribe"
			labelClass="max-sm:hidden"
		>
			{#snippet off(cls)}
				<BellPlus class={cls} />
			{/snippet}
			{#snippet onIcon(cls)}
				<BellMinus class={cls} />
			{/snippet}
			{#snippet err(cls)}
				<TriangleAlert class={cls} />
			{/snippet}
		</ToggleFaces>
	</Button>
</Tooltip>
<span role="status" aria-live="polite" class="sr-only">{error ?? ""}</span>
