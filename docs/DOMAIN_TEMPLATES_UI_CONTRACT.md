# Domain templates on the Domains screen

The Domains screen lists the templates from `GET /v1/domain-templates?project=<id>` for the project selected in the sidebar. Changing the project loads that project's catalogue again. The API contract is `docs/DOMAIN_TEMPLATES_API_CONTRACT.md`.

Each template is a card with its title, summary, role count, workflows, and either **Activated** or **Not activated**. No template is required.

**Activate** opens an inline panel on that card:

1. The template's roles are checkboxes. Recommended roles start checked. **All** and **None** set the whole list. None is allowed.
2. Required parameters start with the suggested value and stay editable. An empty required parameter keeps **Activate** disabled and skips preview.
3. A preview request runs when the selection and parameters are ready. The panel lists creates, merges, keeps, conflicts, and workflows that are not playable, including who is missing. **Activate** stays disabled until that preview succeeds.

A successful activation says **Activated. Restart hboard to use it.** and shows `hboard restart` with the same copy control used elsewhere. The screen does not restart the daemon.

**Remove** on an activated template asks, inline, what is deleted and what is kept. `409 domain_in_use` lists up to 20 open records, each linked to its record, and says when more remain.

`403 local_owner_required` and `403 wrong_credential` say to do it from the machine that runs hboard and show `hboard domain add <id>`. Other owner refusals use the same wording as the rest of the app.

When the project has no activated domain, the screen starts with an offer to activate a template.
