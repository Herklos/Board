# Links and tags in the interface

The board and the roadmap show at most three tag chips on a card, then `+N`.
Every card keeps a fixed meta block for chips, a blocked-by line, and a
linked-record count, so the card does not change height when those values
arrive. `Blocked by N` means an agent will not take the task until the
dependencies are settled.

A record page groups links by type. Each row shows the other record’s title
and status and links to its page. A missing target reads `Not found: <id>`.
Tags are listed on the same page.

The tag menu matches the domain menu. It reads `GET /v1/tags`, stores `tag=`
in the URL, and intersects with `domain=`. All tags is the first option.
Changing the tag or the domain starts again at the first page.

On a new item, the owner can type tags. A tag is 1 to 32 characters from
`a-z`, `0-9`, `-`, `_`, `/`, and `:`, at most 12, shown in lowercase. Depends
on and Related to can pick an existing record by title or create one now.
The form says the limit before send: 10 new records and 30 links. The
interface names the item when the daemon returns `dependency_cycle`,
`duplicate_link`, `link_self`, `invalid_tag`, `too_large`, or `links[N]`.
When the cycle names a record, the message names that record.

A session that is not the owner does not get a tag field. A `403` with
`tags_owner_only` says only the owner can change tags.

There was no owner route to edit links or tags on a record that already
exists. `PATCH /v1/records/{id}/links-tags` is that route. The record page
saves tags and can add a dependency with an explicit button and an
`aria-live` status.
