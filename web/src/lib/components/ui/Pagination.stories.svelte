<script module lang="ts">
	import { defineMeta } from "@storybook/addon-svelte-csf";
	import Pagination from "#lib/components/ui/Pagination.svelte";

	const { Story } = defineMeta({
		title: "UI/Pagination",
		component: Pagination,
		tags: ["autodocs"],
		argTypes: {
			page: { control: { type: "number" } },
			total: { control: { type: "number" } },
			labels: { control: { type: "boolean" } },
			disabled: { control: { type: "boolean" } }
		},
		args: {
			page: 1,
			total: 10
		}
	});
</script>

<Story name="First page" />
<Story name="Middle page" args={{ page: 5, total: 10 }} />
<Story name="Last page" args={{ page: 10, total: 10 }} />
<Story name="Few pages" args={{ page: 2, total: 3 }} />
<Story name="Single page" args={{ page: 1, total: 1 }} />
<Story name="Many pages" args={{ page: 12, total: 40 }} />
<Story name="With labels" args={{ page: 5, total: 10, labels: true }} />
<Story name="Disabled" args={{ page: 5, total: 10, disabled: true }} />

<!-- slots are sized from `total`, so a four-digit range keeps one width across the
     whole row instead of widening as the current page gains a digit -->
<Story name="Four-digit range" args={{ page: 1234, total: 5000 }} />
