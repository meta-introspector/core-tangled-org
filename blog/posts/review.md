---
atroot: true
template:
slug: review
title: revisiting the pull-request interface
subtitle: an attempt at fixing some gripes with the PR UI
date: 2026-04-28
image: https://assets.tangled.network/blog/hidden-ref.png
authors:
  - name: Akshay
    email: akshay@tangled.sh
    handle: oppi.li
draft: true
---

I have a few nits with the pull-request interface on
traditional forges:

- the diff is not shown up front, it is typically on
  separate tab
- comments are rendered inside the diff
- inline comments are attached to a single line

To redesign the PR page for Tangled, I wanted to address
these nits. As with every interface, some folks may be
acclimatized to one design, and would rather not see it
changed.

## diffs up front

Code and review are equally important in code-review. It
would be criminal to put them on separate tabs, but most
forges do:

<figure class="max-w-[550px] m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/Separate%20tabs.png">
    <img class="my-1 h-auto max-w-full" src="https://assets.tangled.network/blog/pr-review-ui/Separate%20tabs.png">
  </a>
</figure>

Let's move the diff into the main view, evicting
conversations for now:

<figure class="max-w-[550px] m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/Diff%20inline.png">
    <img class="my-1 h-auto max-w-full" src="https://assets.tangled.network/blog/pr-review-ui/Diff%20inline.png">
  </a>
</figure>

To deal with the comments now, they *could* be overlaid on the
diff, like GitHub does...

<figure class="max-w-[550px] m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/Overlaid%20comments.png">
    <img class="my-1 h-auto max-w-full" src="https://assets.tangled.network/blog/pr-review-ui/Overlaid%20comments.png">
  </a>
</figure>

... but this makes the code hard to read. Review systems
like Figma and Google docs put the conversations off to the
right. This is especially nice with code review, because you
tend to want to jump around the diff as you author the
comment, or jump around the diff as you read a review:

<figure class="max-w-[550px] m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/More%20convos%20inline.png">
    <img class="my-1 h-auto max-w-full" src="https://assets.tangled.network/blog/pr-review-ui/More%20convos%20inline.png">
  </a>
</figure>

Nowadays, forges include a filetree to the left, so lets add
that in as well:

<figure class="max-w-[550px] m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/Add%20file%20tree.png">
    <img class="my-1 h-auto max-w-full" src="https://assets.tangled.network/blog/pr-review-ui/Add%20file%20tree.png">
  </a>
</figure>

It's definitely *cozy*, so all panels should be collapsible:

<figure class="max-w-[550px] m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/Convos%20can%20be%20collapsible.png">
    <img class="my-1 h-auto max-w-full border-none" src="https://assets.tangled.network/blog/pr-review-ui/Convos%20can%20be%20collapsible.png">
  </a>
</figure>


## authoring review comments

When writing review comments, you often want to scroll up
and down through the diff to build an understanding of the
change. If the UI opened up a comment box in place...

<figure class="max-w-full m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/In-place%20comment%20authoring%20is%20a%20struggle.png">
    <img class="my-1 h-auto max-w-full border-none" src="https://assets.tangled.network/blog/pr-review-ui/In-place%20comment%20authoring%20is%20a%20struggle.png">
  </a>
</figure>

... it makes it hard to type out the comment *and* scroll
through the diff.

<!-- animate this? -->

We could put comment authoring off to the side:

<figure class="max-w-full m-auto flex flex-col items-center justify-center">
  <a href="https://assets.tangled.network/blog/pr-review-ui/Conversation%20scrolls%20separately%20from%20diff.png">
    <img class="my-1 h-auto max-w-full border-none" src="https://assets.tangled.network/blog/pr-review-ui/Conversation%20scrolls%20separately%20from%20diff.png">
  </a>
</figure>

This not only allows scrolling the diff separately, but also
lets you write comments free-form in text-box, so you could
reference multiple hunks in a single comment. A comment is
not attached to a single location:

<!-- reference multiple hunks -->

## implementation

First, on the topic of rendering large diffs. Diffs are
inherently super heavy DOM objects. Each diff line needs to
include a:

- line number
- diff symbol
- red/green/neutral background
- line content

And this is without syntax-highlighting or character-wise
diffing! Here, I sympathize with GitHub and the likes. The
only way to not crash the page on larger diffs is to just
hide them or use simpler HTML representations.

As for the collapsible panels, this is easily implemented
using plain CSS! By turning all toggles into checkboxes, we
can use the `:checked` pseudo class:

```css
#comment-panel {
    display: hidden;
}

#toggle:checked ~ #comment-panel {
    display: block;
}
```

Finally, to author comments, you can just copy the link to
the line you want to refer to, and paste that into the text
box on the side:

<!-- paste link into comment box -->

With a bit of JS, this can be automated with a
click-to-comment style interface, which populates the
comment box with the link to that line:

<!-- show click-to-comment video -->

Each comment is simply a free-form text message with links
to code, clicking a link scrolls the page down to the
target:

<!-- show clicking link video -->

## notes

with a few minor rearrangements, i believe we have made
genuine improvements to the standard PR interface offered by
GitHub, GitLab or Forgejo:

- zero extra clicks to view the diff
- diff and conversation can be read side-by-side
- JS-optional reviewing and commenting
