<script lang="ts">
	import { resolve } from "$app/paths";
	import X from "$icon/x";
	import Button from "$lib/components/ui/Button.svelte";
	import User from "$lib/components/ui/User.svelte";
	import {
		notificationHref,
		notificationIcon,
		notificationPhrase,
		notificationTarget,
		notificationTone
	} from "./notification";
	import type { NotificationSummary } from "./types";

	interface Props {
		notification: NotificationSummary;
		// svelte-sonner hands this to every component toast
		closeToast?: () => void;
	}

	let { notification, closeToast }: Props = $props();

	const Icon = $derived(notificationIcon(notification.type));
	const href = $derived(resolve(notificationHref(notification) as "/"));
	const target = $derived(notificationTarget(notification));

	const label = $derived(
		[
			notification.actor.handle,
			notificationPhrase(notification),
			target,
			notification.subject && `#${notification.subject.number} ${notification.subject.title}`
		]
			.filter(Boolean)
			.join(" ")
	);

	// a swipe ends with the pointer down and up on the link, which the browser
	// reports as a click. past this distance the gesture is a drag, not a click.
	const DRAG_SLOP = 6;

	let origin: { x: number; y: number } | null = null;

	const track = (event: PointerEvent) => {
		origin = { x: event.clientX, y: event.clientY };
	};

	const open = (event: MouseEvent) => {
		const dragged =
			origin !== null &&
			Math.hypot(event.clientX - origin.x, event.clientY - origin.y) > DRAG_SLOP;
		origin = null;
		if (dragged) {
			event.preventDefault();
			return;
		}
		closeToast?.();
	};
</script>

<!--
	the link covers the card rather than wrapping it, so the close button can share
	a row with the icon and the actor without nesting inside it
-->
<div
	class="relative flex w-fit max-w-104 min-w-86 flex-col gap-1 rounded-sm border border-border-default bg-background-default p-3 text-foreground-default shadow-regular transition-[background-color] duration-75 ease-in hover:bg-background-subtle"
>
	<!-- a native link drag cancels the pointer stream sonner swipes with -->
	<a
		{href}
		draggable="false"
		onpointerdown={track}
		onclick={open}
		aria-label={label}
		class="absolute inset-0 rounded-sm no-underline hover:no-underline"
	></a>

	<div class="flex items-center gap-3">
		<Icon class="size-3.5 shrink-0 {notificationTone(notification.type)}" aria-hidden="true" />

		<div class="flex min-w-0 grow items-center gap-1.5 typography-paragraph-small">
			<User
				handle={notification.actor.handle}
				did={notification.actor.did}
				size="small"
				class="shrink-0 text-foreground-default"
			/>
			<span class="truncate text-foreground-muted">
				{notificationPhrase(notification)}
				{#if target}
					<span class="text-foreground-default">{target}</span>
				{/if}
			</span>
		</div>

		<Button
			variant="ghost"
			size="mini"
			icon={X}
			onclick={() => closeToast?.()}
			class="relative shrink-0 text-foreground-placeholder hover:text-foreground-muted"
			aria-label="Dismiss notification"
		/>
	</div>

	{#if notification.subject}
		<div class="flex min-w-0 gap-1 pl-6.5 typography-paragraph-small text-foreground-muted">
			<span>#{notification.subject.number}</span>
			<span class="truncate">{notification.subject.title}</span>
		</div>
	{/if}
</div>
