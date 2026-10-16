<script module lang="ts">
	import { defineMeta, type StoryContext } from "@storybook/addon-svelte-csf";
	import { expect } from "storybook/test";
	import VerifyEmailRoute from "./+page.svelte";
	import {
		deliberiUrl,
		failed,
		installEmailFetch,
		offline,
		ok,
		pending,
		unverifiedEmail
	} from "#fixtures/emails.ts";

	type PlayContext = Pick<StoryContext<Record<string, unknown>>, "canvas">;

	const link = (token?: string) => ({
		sveltekit_experimental: {
			state: {
				page: {
					data: { publicConfig: { deliberiUrl } },
					url: new URL(
						token ? `/verify/email?token=${token}` : "/verify/email",
						"https://tangled.example.test"
					)
				}
			}
		}
	});

	const verifying = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByText("Verifying your email address…")).toBeVisible();
	};

	const verified = async ({ canvas }: PlayContext) => {
		await expect(await canvas.findByRole("heading", { name: "Email verified" })).toBeVisible();
		await expect(canvas.getByText(unverifiedEmail)).toBeVisible();
		await expect(canvas.getByText(/return to the tab you started in/i)).toBeVisible();
		await expect(canvas.queryByRole("link", { name: /go to email settings/i })).toBeNull();
	};

	const failedWith =
		(message: string) =>
		async ({ canvas }: PlayContext) => {
			await expect(
				await canvas.findByRole("heading", { name: "Verification failed" })
			).toBeVisible();
			await expect(canvas.getByText(message)).toBeVisible();
			await expect(canvas.getByRole("link", { name: /go to email settings/i })).toBeVisible();
		};

	const { Story } = defineMeta({
		title: "Settings/VerifyEmailPage",
		component: VerifyEmailRoute,
		tags: ["autodocs"],
		beforeEach: installEmailFetch
	});
</script>

<Story
	name="Verifying"
	play={verifying}
	parameters={{ ...link("3lk2verify"), deliberi: { verifyEmail: pending } }}
/>

<Story
	name="Verified"
	play={verified}
	parameters={{
		...link("3lk2verify"),
		deliberi: { verifyEmail: ok({ email: unverifiedEmail }) }
	}}
/>

<Story
	name="Invalid link"
	play={failedWith("The verification link is invalid or has already been used.")}
	parameters={{ ...link("3lk2verify"), deliberi: { verifyEmail: failed(400) } }}
/>

<Story
	name="Service unavailable"
	play={failedWith("Could not reach the verification service (503).")}
	parameters={{ ...link("3lk2verify"), deliberi: { verifyEmail: failed(503) } }}
/>

<Story
	name="Offline"
	play={failedWith("Could not reach the verification service. Please try again.")}
	parameters={{ ...link("3lk2verify"), deliberi: { verifyEmail: offline } }}
/>

<Story
	name="Missing token"
	play={failedWith("This verification link is missing its token.")}
	parameters={link()}
/>
