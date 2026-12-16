# Clockify package
MCP URL: https://mcp.example.com/clockify. OAuth invocation scope: clockify:invoke. Separate account audience https://mcp.example.com/account with clockify:credentials for the credential API.

The gateway serves its own Clockify tools (`native = "clockify"` in manifest.toml) on the Clockify REST API, with the user's saved API key. Clockify's hosted MCP server only covers time, reports and timesheet audit; it has no expense or mileage tools.

| Tool | Does |
|---|---|
| clockify_ophalen | projects, tasks, clients, users, expense categories, tags |
| clockify_tijd_boeken / _ophalen / _omschrijven / _inkorten / _verwijderen | own time entries, Dutch local time, read back and overlap checked |
| clockify_rit_boeken | kilometres (manual) in a km category; return = two expenses, each rounded up to whole km |
| clockify_expense_boeken / clockify_expenses_ophalen / clockify_expense_verwijderen | expenses (declaraties) by amount or quantity |
| clockify_expense_bijlage_toevoegen | attach a PDF receipt to an existing own expense (multipart PUT, `changeFields=FILE`); refuses to overwrite unless `vervangen=true`; reads back that amount, date, project etc. are unchanged and re-opens the stored file |
| clockify_rapport | own hours (grouped by project, description or tag), visible colleague hours via Reports, own expenses and unique days |

Ported from agentworker's Clockify tools, without Google Maps routes and agentworker's booking codes.

Receipt input: `bestand` is declared as a ChatGPT file parameter (`_meta["openai/fileParams"]`), so ChatGPT sends `{download_url, file_id}`; the gateway downloads it over public HTTPS only (no redirects, private addresses refused, max 10 MB, must be a complete PDF). A `file_id` without `download_url` is refused: it is not an upload. Other clients can send `bestand_base64` (bounded by the 2 MiB MCP body limit, so about 1.5 MB of PDF). Field names follow the OpenAPI spec (`changeFields`, `userId`, `categoryId`, `file`); the help article's Postman example uses snake_case (`user_id`, `category_id`). Expenses require a Clockify plan with expenses enabled and km categories with unit `km` and a rate. Only the global API host is configured; regional workspaces need `url`/`reports` set to the regional hosts. Tested against a local fake of the Clockify API; live Clockify behaviour still needs a real check.
