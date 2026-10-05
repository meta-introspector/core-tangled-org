<script lang="ts">
	import { setVolume } from "cuelume";
	import FeatureStack from "$lib/components/home/FeatureStack.svelte";
	import HackableSection from "$lib/components/home/HackableSection.svelte";
	import Hero from "$lib/components/home/Hero.svelte";
	import HomeCta from "$lib/components/home/HomeCta.svelte";
	import SelfHostSection from "$lib/components/home/SelfHostSection.svelte";
	import SocialWall from "$lib/components/home/SocialWall.svelte";
	import { socialPosts } from "$lib/components/home/content";

	const VOLUME = 0.7;

	setVolume(VOLUME);
</script>

<div class="font-features-['kern'_1,'liga'_1,'cv05'_1]">
	<Hero />
	<FeatureStack />
	<HackableSection />
	<SelfHostSection />
	<SocialWall posts={socialPosts} />
	<HomeCta />
</div>
