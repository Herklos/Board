# PL-119 — T3 Code, partie 3 (2026-12-06)

Base `4d83364d`, CLI et serveur `v0.1.14-nightly.20261205.5748`. Les essais complètent [PL-80](PL-80-t3-code.md) et [PL-116](PL-116-t3-code-2.md) ; ils n'utilisent pas le serveur du propriétaire.

**Budget : 0/6 threads créés, aucun ID de thread, aucun appel modèle observé.** Une seule tentative Cursor (`Reply OK`), rejetée avant création. `pl119-missing-thread` ci-dessous est une cible fictive, pas un ID créé.

## 1. Authentification MCP — vérifiée sur loopback

Chaque serveur est lancé avec `env -i HOME="$tmp/home" PATH="$PATH" t3 serve --base-dir "$tmp/base" --host 127.0.0.1 --port "$port" --no-browser`. `$tmp` vient de `mktemp -d /private/tmp/pl119.XXXXXX` ; le port est choisi par bind loopback sur `0`. Les requêtes HTTP ne passent par aucun proxy.

Séquence HTTP reproduite avec Python standard, valeurs secrètes conservées en mémoire :

1. `GET /.well-known/oauth-authorization-server` annonce le grant `authorization_code`, PKCE `S256`, les scopes `orchestration:read` et `orchestration:operate` et les endpoints `/oauth/mcp/{register,authorize,token,revoke}`. `POST /oauth/mcp/register` avec `client_name` et `redirect_uris` (callback loopback) → `201`, `client_id`. `GET /oauth/mcp/authorize` → `302 /connect-agent` ; aucun navigateur n'est nécessaire pour l'étape suivante.
2. `t3 auth pairing create --base-dir "$tmp/base" --scope orchestration:read --ttl 5m --json` donne un `credential` jetable. Pour Supervisé, répéter `--scope` avec `orchestration:operate` en plus. Le TTL de cinq minutes est demandé pour le code d'appairage, pas pour le bearer final.
3. Envoyer `POST /oauth/mcp/decision` avec `Origin: http://127.0.0.1:<port>` et un JSON `{authorization: {...}, decision: {_tag: "pairing-code", access: "<mode>", code: "<credential>"}}`. `authorization` contient `response_type=code`, `client_id`, `redirect_uri`, `resource=<base>/mcp`, `state`, `code_challenge=base64url(SHA256(verifier))` sans padding, et `code_challenge_method=S256`. Les modes essayés sont `read-only` et `approval-required` (Supervised). Le discriminant est `_tag`, pas `type` (`400` avec ce dernier). `POST /oauth/mcp/approval` anonyme → `200` avec `clientName`, `environmentHost`, `redirectHost` ; il ne délivre pas de bearer.
4. `decision` → `200` avec `redirectTo`. Lire `code`, `iss` et `state` de l'URL sans suivre le callback ; `state` correspond dans les deux essais. `POST /oauth/mcp/token` en formulaire avec `grant_type=authorization_code`, `code`, `redirect_uri`, `client_id`, `code_verifier` et `resource` → `200` ; un rejeu du code → `400 invalid_grant`.
5. `POST /mcp`, bearer OAuth et `Accept: application/json, text/event-stream`, **sans** `Origin` → `200`. Envoyer `initialize` puis `notifications/initialized` et `tools/list` (reprendre `Mcp-Session-Id` si fourni). Avec `Origin` loopback sur `/mcp`, les mêmes modes donnaient `403`. Le bearer hôte rejeté dans PL-116 n'est pas le bearer OAuth issu de cet échange.

| Consentement | Scope renvoyé | `expires_in` | `initialize` (offre `2025-03-26`) | `tools/list` / appel interrupt sur ID fictif |
|---|---|---:|---|---|
| `read-only` | `orchestration:read` | `2592000` (30 j annoncés) | `200`, `2025-06-18` | `200` / `capability_denied` |
| `approval-required` | `orchestration:read orchestration:operate` | `2592000` | `200`, `2025-06-18` | `200` / `thread_not_found` |

`tools/list` affiche `t3_thread_interrupt` dans les deux modes : la présence d'un outil ne prouve pas l'autorisation de l'appeler. Les erreurs des appels ci-dessus sont dans le résultat MCP (`isError: true`), malgré HTTP `200`. Non vérifiés : expiration réelle, révocation, réutilisation après redémarrage, jeu minimal pour chaque autre outil et compatibilité entre builds. Le protocole négocié n'est pas la version du binaire.

## 2–5. Approvals, états, redémarrage et HBoard

| Question | Vérifié | Non vérifié |
|---|---|---|
| 2. Supervised | Consentement `approval-required` obtenu. `tools/list` expose `t3_pending_request` (`action` obligatoire ; `answers`, `requestId`, `threadId` et `environmentId` annoncés). Un appel sans `action` renvoie JSON-RPC `-32602`. | Déclenchement, lecture et traitement d'une approbation réelle ; comportement sans réponse et éventuel délai. Le consentement OAuth n'est pas une approbation de tour. |
| 3. États externes | CLI `t3 thread list --base-dir … --project … --json` → `[]` après le refus Cursor. L'API `t3_thread_list` expose `statuses` et renvoie `target_required` en l'absence de `projectId` ou `allProjects: true`. | Transitions `idle`, `running`, `waiting`, `ended`, `error` et mapping stable. Le refus de lancement n'est pas l'état `error` d'un thread ; `completed` reste l'observation historique de PL-80. |
| 4. Redémarrage / arrêt | L'API expose `t3_thread_interrupt` (`threadId` obligatoire ; `stop`, `runId`, `reason`, `clientRequestId`, `environmentId` annoncés). Le test ID fictif distingue refus d'accès et cible absente. | Interrupt et stop effectifs, persistance du thread, relecture et reprise d'un tour en cours. Aucun thread à redémarrer ; le retour de l'endpoint seul est déjà couvert par PL-116. |
| 5. HBoard | Aucun nouveau résultat de bout en bout. | `join` et `claim_next` avec jeton enrôlé, transfert sans prompt, absence du jeton des sorties et des données T3. Aucun daemon HBoard lancé : aucun thread Cursor n'a pu atteindre le daemon. PL-80 ne prouve que le chargement du MCP projet et le rejet d'un canari invalide. |

### Blocage Cursor et nettoyage

`HOME=<temporaire> cursor-agent status` (sans `CURSOR_API_KEY`) → `Not logged in`. Dans une base neuve et un environnement nettoyé, `t3 project add --base-dir … "$tmp/project"` crée le projet `64b1a83f-2cfc-40c2-97cb-7104bb25ad7e`, puis :

```text
t3 thread start --base-dir … --provider cursor --model gpt-6.2-sol --option reasoning=low --wait --json "$tmp/project" 'Reply OK'
Provider instance "cursor" is disabled for project 64b1a83f-2cfc-40c2-97cb-7104bb25ad7e.
t3 thread list --base-dir … --project "$tmp/project" --json
[]
```

Le blocage est l'absence d'une instance Cursor active et authentifiée sous le HOME jetable. Aucun mécanisme de réutilisation en lecture seule du login depuis ce HOME n'a été validé. Aucun transfert de fichiers d'authentification, changement de configuration réelle ou nouvel accès fournisseur n'a été tenté. Il reste à qualifier le login dans un profil isolé avant toute nouvelle tentative.

Chaque serveur de test a été arrêté par son PID lancé dans le shell, et son HOME, sa base et son éventuel projet supprimés par le trap. Aucun contact avec le T3 du propriétaire ni avec HBoard sur `7878`. Les captures n'ont affiché ni codes ni bearers ; cela ne constitue pas un test de non-fuite pour un vrai jeton HBoard.
