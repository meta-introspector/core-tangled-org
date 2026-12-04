<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { expect, fn, screen, userEvent, waitFor, within } from "storybook/test";
	import { ClientResponseError } from "@atcute/client";
	import { holdErrorReset } from "#storybook/holdErrorReset.ts";
	import PipelineRetryButton from "#lib/components/repo/pipelines/PipelineRetryButton.svelte";

	const { Story } = defineMeta({
		title: "Repo/Pipelines/PipelineRetryButton",
		component: PipelineRetryButton,
		args: { workflowName: "deploy-gcp-dev.yml" }
	});

	const retryButton = (canvas: ReturnType<typeof within>) => canvas.getByTestId("retryPipeline");
</script>

<Story
	name="Retrying"
	args={{ retry: fn(() => new Promise<void>(() => {})) }}
	play={async ({ canvas, args }) => {
		await userEvent.click(retryButton(canvas));
		await expect(args.retry).toHaveBeenCalledOnce();
		await waitFor(() => expect(retryButton(canvas)).toBeDisabled());
	}}
/>

<Story
	name="Retry failed"
	args={{ retry: () => Promise.reject(new Error("PipelineNotRetryable")) }}
	beforeEach={holdErrorReset}
	play={async ({ canvas }) => {
		await userEvent.click(retryButton(canvas));
		await waitFor(() => expect(retryButton(canvas)).toHaveAttribute("data-variant", "danger"));
		await expect(retryButton(canvas)).toBeEnabled();
		await userEvent.hover(retryButton(canvas));
		await waitFor(() =>
			expect(screen.getByRole("tooltip")).toHaveTextContent("Something went wrong")
		);
	}}
/>

<Story
	name="Retry failure clears"
	args={{ retry: () => Promise.reject(new Error("PipelineNotRetryable")) }}
	play={async ({ canvas }) => {
		await userEvent.click(retryButton(canvas));
		await waitFor(() => expect(retryButton(canvas)).toHaveAttribute("data-variant", "danger"));
		await waitFor(
			() => expect(retryButton(canvas)).toHaveAttribute("data-variant", "default"),
			{
				timeout: 3000
			}
		);
	}}
/>

<Story
	name="Repository authority unavailable"
	args={{
		retry: () =>
			Promise.reject(
				new ClientResponseError({
					status: 503,
					data: { error: "AuthorityUnavailable" }
				})
			)
	}}
	beforeEach={holdErrorReset}
	play={async ({ canvas }) => {
		await userEvent.click(retryButton(canvas));
		await waitFor(() => expect(retryButton(canvas)).toHaveAttribute("data-variant", "danger"));
		await userEvent.hover(retryButton(canvas));
		await waitFor(() =>
			expect(screen.getByRole("tooltip")).toHaveTextContent(
				"Couldn't confirm your access with the knot. Try again in a moment."
			)
		);
	}}
/>
