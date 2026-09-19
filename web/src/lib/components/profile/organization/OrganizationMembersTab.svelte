<script lang="ts">
	import FollowCard from "$lib/components/profile/FollowCard.svelte";
	import { organizationMembers } from "$lib/components/profile/organization/mock";
</script>

<section class="space-y-md">
	<h2 class="px-xs typography-heading-4 font-medium">Members</h2>
	<div class="grid gap-md md:grid-cols-2">
		{#each organizationMembers as person (person.did)}
			<FollowCard {person} border background followButton={false} />
		{/each}
	</div>
</section>
