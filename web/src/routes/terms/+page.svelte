<!--
SPDX-FileCopyrightText: 2025-2026 Tangled Labs Oy
SPDX-License-Identifier: LicenseRef-Tangled-Brand
-->

<script lang="ts">
	import { resolve } from "$app/paths";
	import LegalPage, { type LegalSection } from "#lib/components/landing/legal/LegalPage.svelte";
	import Meta from "#lib/components/seo/Meta.svelte";

	const CONTACT = "team@tangled.org";

	const SECTIONS: LegalSection[] = [
		{ id: "acceptance", title: "Acceptance of Terms", body: acceptance },
		{ id: "accounts", title: "Your Account", body: accounts },
		{ id: "termination", title: "Suspension and Termination", body: termination },
		{ id: "acceptable-use", title: "Acceptable Use", body: acceptableUse },
		{ id: "content", title: "Content and Intellectual Property", body: content },
		{ id: "self-hosting", title: "Self-Hosted Infrastructure", body: selfHosting },
		{ id: "privacy", title: "Privacy", body: privacy },
		{ id: "disclaimers", title: "Disclaimers", body: disclaimers },
		{ id: "liability", title: "Limitation of Liability", body: liability },
		{ id: "indemnification", title: "Indemnification", body: indemnification },
		{ id: "governing-law", title: "Governing Law", body: governingLaw },
		{ id: "changes", title: "Changes to These Terms", body: changes },
		{ id: "contact", title: "Contact", body: contact }
	];
</script>

<Meta
	title="Terms of Service · Tangled"
	description="The terms that govern your use of Tangled and the services run by Tangled Labs Oy."
	canonical="https://tangled.org/terms"
/>

{#snippet intro()}
	<p>
		Welcome to Tangled. These Terms of Service (“Terms”) govern your access to and use of the
		Tangled platform and the services we run for it, including the tangled.org web app, our
		hosted knots, spindles and account hosting (together, the “Service”). The Service is
		operated by Tangled Labs Oy, a company registered in Finland (“Tangled”, “we”, “us” or
		“our”).
	</p>
{/snippet}

{#snippet acceptance()}
	<p>
		By accessing or using the Service, you agree to be bound by these Terms. If you disagree
		with any part of them, you may not use the Service.
	</p>
	<p>
		You must be at least 16 years old to use the Service. If you use the Service on behalf of an
		organization, you agree to these Terms on its behalf and confirm that you have the authority
		to do so.
	</p>
{/snippet}

{#snippet accounts()}
	<p>
		Tangled is built on the AT Protocol. You can create an account hosted by us (with a handle
		under tngl.sh), or sign in with an AT Protocol account you already have with another
		provider, such as Bluesky or your own server.
	</p>
	<p>
		When you create an account with us, you agree to provide accurate information and to keep it
		up to date. You are responsible for keeping your credentials secure and for all activity
		under your account, including activity by automated tools, scripts or agents that you
		authorize to act on your behalf.
	</p>
	<p>
		If your account is hosted by another provider, that provider's own terms also apply to your
		account and the data it stores.
	</p>
{/snippet}

{#snippet termination()}
	<h3>Important notice</h3>
	<p>
		<strong
			>We may suspend, restrict or terminate your access to the Service at any time, at our
			sole discretion.</strong
		>
		This includes, but is not limited to, violations of these Terms, spam, abuse, or any other behaviour
		we consider harmful to the Service or to other people using it.
	</p>
	<p>
		For accounts we host, termination may result in the loss of access to your account,
		repositories and other content. For accounts hosted elsewhere, it means we stop providing
		the Service to you and stop serving your content through it; your data on servers we don't
		run is not affected. We are not obliged to give advance notice, though we may do so.
	</p>
	<p>You can stop using the Service and delete an account we host at any time.</p>
{/snippet}

{#snippet acceptableUse()}
	<p>You agree not to use the Service to:</p>
	<ul>
		<li>Violate any applicable laws or regulations</li>
		<li>Infringe upon the rights of others</li>
		<li>
			Upload, store or share content that is illegal, harmful, threatening, abusive,
			harassing, defamatory, obscene or otherwise objectionable
		</li>
		<li>
			Send spam, including automated or AI-generated issues, pull requests or comments in bulk
		</li>
		<li>Engage in phishing or other deceptive practices</li>
		<li>Gain or attempt to gain unauthorized access to the Service or to other accounts</li>
		<li>
			Misuse shared resources, for example by running cryptocurrency mining or other workloads
			unrelated to your projects on our hosted CI
		</li>
		<li>Interfere with or disrupt the Service or the servers connected to it</li>
	</ul>
{/snippet}

{#snippet content()}
	<p>
		You retain ownership of the content you publish through the Service. By publishing content,
		you grant us a non-exclusive, worldwide, royalty-free license to store, copy, display and
		distribute it as necessary to operate and provide the Service.
	</p>
	<p>
		This license does not replace the license you choose for your code. Public repositories and
		the records you publish on the AT Protocol, such as issues, comments and stars, are public:
		anyone can view them, and other services on the network can read and display them.
	</p>
{/snippet}

{#snippet selfHosting()}
	<p>
		You can run your own knots, spindles and account hosting and connect them to Tangled. If you
		do, you are the operator of that infrastructure and are responsible for it and for the data
		it holds. These Terms apply to your use of the parts of the Service we run.
	</p>
{/snippet}

{#snippet privacy()}
	<p>
		Our <a href={resolve("/privacy")}>Privacy Policy</a> explains how we collect and use personal
		data, and forms part of these Terms.
	</p>
{/snippet}

{#snippet disclaimers()}
	<p>
		The Service is provided on an “as is” and “as available” basis. To the extent permitted by
		law, we make no warranties, express or implied, including warranties of merchantability,
		fitness for a particular purpose or non-infringement.
	</p>
{/snippet}

{#snippet liability()}
	<p>
		To the extent permitted by law, Tangled and its directors, employees, partners, agents,
		suppliers and affiliates are not liable for any indirect, incidental, special, consequential
		or punitive damages, including loss of profits, data, use or goodwill, resulting from your
		use of the Service.
	</p>
	<p>
		Nothing in these Terms limits liability that cannot be limited by law, including any rights
		you have under mandatory consumer protection law.
	</p>
{/snippet}

{#snippet indemnification()}
	<p>
		You agree to defend, indemnify and hold harmless Tangled and its affiliates, officers,
		directors, employees and agents from any claims, damages, losses, liabilities, costs and
		expenses (including reasonable legal fees) arising from your use of the Service or your
		violation of these Terms.
	</p>
{/snippet}

{#snippet governingLaw()}
	<p>
		These Terms are governed by the laws of Finland, without regard to its conflict of law
		provisions. If you are a consumer, you also keep the protection of the mandatory laws of the
		country where you live.
	</p>
{/snippet}

{#snippet changes()}
	<p>
		We may modify or replace these Terms at any time. If a change is material, we will try to
		give at least 30 days' notice before it takes effect. By continuing to use the Service after
		a change takes effect, you agree to the updated Terms.
	</p>
{/snippet}

{#snippet contact()}
	<p>
		If you have any questions about these Terms, contact us at
		<a href="mailto:{CONTACT}">{CONTACT}</a>.
	</p>
{/snippet}

{#snippet note()}
	<p>
		These Terms are effective as of the date shown above. Changes take effect when they are
		posted on this page, except for material changes, which take effect after the notice period
		described above.
	</p>
{/snippet}

<LegalPage
	title="Terms of Service"
	subtitle="A few things you should know."
	updated="October 23, 2026"
	{intro}
	sections={SECTIONS}
	{note}
/>
