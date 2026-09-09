<script lang="ts">
	import FollowCard from "$lib/components/profile/FollowCard.svelte";
	import { organizationMembers } from "$lib/components/profile/organization/mock";
</script>

<section class="space-y-4">
	<h2 class="px-2 typography-heading-4 font-medium">Members</h2>
	<div class="grid gap-4 md:grid-cols-2">
		{#each organizationMembers as person (person.did)}
			<FollowCard {person} border background followButton={false} />
		{/each}
	</div>
</section>
