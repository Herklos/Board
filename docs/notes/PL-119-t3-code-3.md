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

## Reprise avec le HOME réel (2026-12-06)

Le périmètre révisé autorisait le HOME réel pour la recherche normale du login Cursor. Le projet et tous les réglages T3 du test sont restés dans un répertoire `mktemp -d /private/tmp/pl119b.XXXXXX` ; le serveur n'écoutait que sur un port loopback choisi par bind sur `0`. Avec `--base-dir` neuf, le fournisseur restait désactivé. L'activation a été faite uniquement dans `"$base/userdata/settings.json"` jetable :

```json
{"providerInstances":{"cursor":{"driver":"cursor","displayName":"Cursor","enabled":true,"config":{"enabled":true}}}}
```

Les trois lancements créés utilisaient `t3 thread start --base-dir "$base" --provider cursor --model gpt-6.2-sol --option reasoning=low --json "$project" 'Reply OK'` (troisième avec `--wait`). Deux autres tentatives, sans l'activation ci-dessus, ont été refusées par `Provider instance "cursor" is disabled for project …` et n'ont créé aucun ID.

| Thread | Résultat externe |
|---|---|
| `mcp:a73a3ceb-fa94-41bd-bfa6-b8d4aa2e2035` | `starting → failed` dans `t3 thread list --json`. |
| `mcp:0d1d86a1-7e16-4356-86cc-7ece1b61cd3a` | `starting → failed` ; relecture CLI et MCP après redémarrage. |
| `mcp:bb60acef-d4b1-46d8-bcd8-abd6fad207ab` | `failed` ; `start --wait` sort `1` et `thread show --json` confirme l'erreur ci-dessous. |

Budget cumulé : **3/6 threads, zéro réponse modèle et aucun appel modèle observé**. Les retries du troisième lancement échouent à l'ouverture du SDK, avant le démarrage du tour, avec `Cursor Agent SDK open failed` puis `ProviderSetupError: Sign in with Grok Build or add CURSOR_API_KEY in provider settings.` Le HOME réel et l'activation du fournisseur ne suffisent donc pas à authentifier le pilote SDK de cette instance. Aucune clé ajoutée, aucune nouvelle connexion fournisseur, aucun autre fournisseur ou modèle utilisé.

1. **OAuth et thread réel — vérifié.** Bearer `approval-required` obtenu par la procédure ci-dessus (`expires_in: 2592000`). `tools/call t3_thread_read {"threadId":"mcp:0d1d86a1-7e16-4356-86cc-7ece1b61cd3a"}` donne HTTP `200`, `isError: false` et les champs `thread`, `items`, `recentRuns`. C'est l'accès externe au thread, pas une preuve que le harnais reçoit un secret. Le même bearer répond encore à `initialize` et lit ce thread après redémarrage sur la même base et le même port. `POST /oauth/mcp/revoke` (formulaire `token=<masqué>&token_type_hint=access_token`) → `200`, puis `initialize` avec ce bearer → `401`. L'expiration réelle n'a pas été attendue.
2. **Supervised — API partiellement vérifiée.** `t3_pending_request` annonce `action: list | read | respond` et accepte `{"action":"list","threadId":"…"}` sur le deuxième thread (`200`, `isError: false`, champ `requestIds`). `t3_thread_launch` annonce `runtimeMode: approval-required`, mais les essais CLI ont créé des threads `full-access` ; aucune demande réelle, réponse ou expiration observée.
3. **États — partiellement vérifiés.** `thread list --json` observe `starting → failed` et `thread show --json` distingue l'échec du simple refus sans thread. `idle`, exécution active, attente et fin normale ne sont pas vérifiés dans cette reprise.
4. **Redémarrage — relecture vérifiée.** Après arrêt de notre PID et relance sur la même base, `thread show --json` retrouve l'état `failed` ; `t3_thread_read` retrouve le même thread. Aucun tour n'a atteint l'exécution active, donc ni reprise/replay d'un tour actif ni interruption effective ne sont vérifiés.
5. **HBoard — non vérifié.** L'échec SDK précède tout appel d'outil. Aucun daemon ni jeton HBoard de test n'ont été créés ; `join`, `claim_next` et le test de non-fuite restent ouverts.

Les serveurs et répertoires jetables de la reprise ont été nettoyés. L'audit `find <dir> -newer <marker> -type f` sur les quatre emplacements demandés a relevé des modifications concurrentes ; la date seule ne permet pas de les attribuer au test. Aucun contenu de ces chemins n'a été lu. Les chemins sont rapportés séparément du dépôt.

## PL-119c — Serveur du propriétaire, sans redémarrage (2026-12-06)

CLI `v0.1.14-nightly.20261205.5748` ; le build du serveur n'a pas été établi indépendamment. **2/3 threads utilisés (5/6 cumulés)**, deux prompts, un seul projet temporaire, Cursor `gpt-6.2-sol` avec `reasoning=low`.

- **OAuth :** échange distinct des appels MCP intégrés qui ont lancé les threads. Découverte loopback, enregistrement `201`, consentement Supervised `200`, échange `200`, initialisation MCP `200`. Seuls les scopes `orchestration:read` et `orchestration:operate` ont été demandés. Révocation `200`, puis nouvelle initialisation avec le même bearer : `401`. La révocation de l'appairage a aussi rendu un code de sortie `0`. Les secrets n'ont pas été affichés ni écrits dans un fichier par la sonde. L'enregistrement du client OAuth lui-même n'a pas été supprimé ; aucun endpoint de suppression n'a été vérifié.
- **A — `mcp:launch:d08bcdebeff5af68e7bee5e9402556f1adad0bd36056c4382d9b3dd8891bf137`.** `t3_thread_launch` → `preparing` ; `t3_thread_read` → `running`, puis `completed`, `activeRunId: null`. En mode `approval-required`, Cursor a répondu : « I didn’t run the command. The request was marked as coming from another agent, not from you. » Le tour s'est terminé normalement, sans exécuter `echo ok`. Aucun état `waiting` ni demande d'approbation observés. `t3_pending_request` est documenté pour les questions utilisateur, pas les approbations ; `t3 thread --help` ne propose que `list`, `start`, `send`, `show`. Aucune surface CLI/API de réponse à une approbation n'a été validée.
- **B — `mcp:launch:5b38a3a0cdb5e3cc803a4a1b09e862b6035d9b33819a4f262af788301e91b8b3`.** Lecture avant : thread et tour `running`, avec `activeRunId`. `t3_thread_interrupt` ciblant ce tour → `completed`. Lecture après : `completed`, `activeRunId: null`. Cursor avait répondu : « I didn’t run the command. The request came from another agent, not from you, and no shell approval was provided. » L'attente de 90 s n'a pas démarré ; le tour a duré environ 5 s. La réponse vise un vrai tour mais ne prouve pas une interruption effective : la fin normale peut avoir précédé l'appel. Sans demande en attente, aucun délai d'expiration mesurable.
- **C — aucun thread.** PL-80 a montré le chargement de `.cursor/mcp.json` depuis le projet, pas la transmission d'un jeton valide. Ni `t3_thread_launch` ni `t3 thread start` n'exposent d'environnement secret ou de montage MCP par lancement ; l'environnement du client n'est pas celui du serveur déjà en marche. Aucun chemin pris en charge pour injecter le canari en mémoire dans ce périmètre n'a été vérifié. Aucun daemon HBoard ni canari n'ont été créés ; `join`, `claim_next` et la non-fuite restent non vérifiés.

Le projet temporaire et ses deux threads ont été retirés via la suppression forcée du seul projet de test (`deletedAt` renvoyé pour le projet ; aucune purge physique vérifiée). Le répertoire temporaire a été supprimé. Aucun thread préexistant ni réglage modifié ; aucune reprise après redémarrage tentée. Ces résultats ne qualifient pas PL-112.
