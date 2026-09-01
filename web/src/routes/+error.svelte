<script lang="ts">
	import { resolve } from "$app/paths";
	import { page } from "$app/state";
	import SheepGame from "$lib/components/game/SheepGame.svelte";
	import Button from "$lib/components/ui/Button.svelte";
	import ArrowLeft from "$icon/arrow-left";

	const copy = $derived.by(() => {
		switch (page.status) {
			case 404:
				return {
					status: "404",
					title: "Page not found",
					message:
						"The page you're looking for doesn't exist. It may have been moved, deleted, or you have the wrong URL."
				};
			case 503:
				return {
					status: "503",
					title: "Service unavailable",
					message:
						"We were unable to reach the service backing this page. It may be temporarily unavailable."
				};
			default:
				return {
					status: "500",
					title: "Internal server error",
					message:
						page.error?.message ??
						"We encountered an error while processing your request. Please try again later."
				};
		}
	});
</script>

<svelte:head>
	<title>{copy.status} &middot; Tangled</title>
</svelte:head>

<section class="flex min-h-[60vh] flex-col items-center justify-center px-4 text-center">
	<div class="w-full max-w-2xl space-y-8">
		<SheepGame>
			<span
				aria-hidden="true"
				class="w-full typography-heading-0 text-foreground-muted/25 transition-colors duration-200 group-[.night]:text-background-muted"
			>
				{copy.status}
			</span>
		</SheepGame>

		<div class="space-y-4">
			<h1
				class="typography-heading-3 font-bold text-foreground-default sm:typography-heading-2"
			>
				{copy.title}
			</h1>
			<p class="m-auto text-foreground-muted sm:w-2/4">{copy.message}</p>
			<div class="mt-6 flex flex-col items-center justify-center gap-3 sm:flex-row">
				<Button href={resolve("/")} variant="default" icon={ArrowLeft} insetShadow={true}
					>Back to home</Button
				>
			</div>
		</div>
	</div>
</section>
