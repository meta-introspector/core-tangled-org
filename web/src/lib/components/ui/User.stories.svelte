<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import { tangled } from "#fixtures/identities.ts";
	import User from "#lib/components/ui/User.svelte";

	const { Story } = defineMeta({
		title: "UI/User",
		component: User,
		tags: ["autodocs"],
		argTypes: {
			handle: { control: "text" },
			did: { control: "text" },
			size: {
				control: { type: "inline-radio" },
				options: ["header", "large", "regular", "small", "mini"]
			},
			showImage: { control: "boolean" },
			showText: { control: "boolean" },
			link: { control: "boolean" }
		},
		args: {
			handle: "user.tld",
			size: "regular",
			showImage: true,
			showText: true,
			link: true
		}
	});
</script>

<Story name="Default" />
<Story name="With avatar" args={{ did: tangled.did }} />
<Story name="Image only" args={{ showText: false }} />
<Story name="Text only" args={{ showImage: false }} />
<Story name="Not a link" args={{ link: false }} />

<Story name="Sizes" asChild>
	<div class="flex flex-col items-start gap-sm">
		<User handle="user.tld" size="header" />
		<User handle="user.tld" size="large" />
		<User handle="user.tld" size="regular" />
		<User handle="user.tld" size="small" />
		<User handle="user.tld" size="mini" />
	</div>
</Story>
