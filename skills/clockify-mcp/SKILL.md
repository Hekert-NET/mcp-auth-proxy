---
name: clockify-mcp
description: Help een gebruiker zijn Clockify-werkruimte via MCP te verbinden en gebruik de daadwerkelijk beschikbare functies om uren, projecten, onkosten en rapporten zorgvuldig te beheren.
---

# Clockify via MCP

## Verbinden
- Gebruik alleen de door de gebruiker gekozen en geverifieerde Clockify-connector en account. Voor deze installatie is de server `https://mcp.hekert.net/clockify`.
- Bij een serverversie met automatische OAuth-registratie: kies **Verbinden**, log in bij de geverifieerde provider en bevestig het gevraagde recht. Meld een ontbrekende registratieoptie of een fout; vraag nooit om een client secret, wachtwoord, API-sleutel of token in chat. De Clockify API-sleutel hoort alleen in het beveiligde accountportaal, niet in een OAuth-clientveld. Claim nooit dat de verbinding al werkt zonder teruggelezen resultaat.
- Inspecteer na het verbinden de werkelijke tools en gebruik alleen functies die de connector daadwerkelijk aanbiedt. API-documentatie, mocktests en zichtbare menu’s bewijzen geen live bevoegdheid. Controleer werkruimte, account en rechten; een Clockify-login geeft geen toestemming voor een andere applicatie.

## Beschikbare tools (mcp.hekert.net)
- Opzoeken: `clockify_ophalen` (werkruimtes, projecten, taken, clients, gebruikers, expensecategorieën, tags). Standaard geldt de actieve werkruimte; een andere werkruimte geef je mee met `werkruimte_id`.
- Uren: `clockify_tijd_boeken`, `clockify_tijd_ophalen`, `clockify_tijd_omschrijven`, `clockify_tijd_inkorten`, `clockify_tijd_verwijderen`. Tijden in Nederlandse tijd (JJJJ-MM-DDTHH:MM).
- Kilometers: `clockify_rit_boeken` met een kilometercategorie (unit km); heen en terug worden twee expenses, ieder omhoog afgerond op hele km. Geen routeberekening: vraag de afstand.
- Declaraties: `clockify_expense_boeken` (bedrag, of hoeveelheid bij een categorie met tarief), `clockify_expenses_ophalen`, `clockify_expense_verwijderen`.
- Bonnen: `clockify_expense_bijlage_toevoegen` koppelt een pdf (bon/factuur) aan een bestaande eigen expense, met id, datum en versie uit `clockify_expenses_ophalen`. Geef de pdf uit de chat mee als `bestand` (of als `bestand_base64`). Er komt geen nieuwe expense bij; bedrag, datum en project blijven gelijk en worden teruggelezen. Een bestaande bijlage wordt alleen met `vervangen=true` overschreven.
- Rapporten: `clockify_rapport` (eigen uren per project/omschrijving/tag, zichtbare collega-uren, eigen expenses en unieke dagen).
- Wijzigen of verwijderen vereist eerst lezen voor id en versie. Indienen ter goedkeuring en facturen maken zijn niet beschikbaar.

## Lezen en boeken
- Lees vóór boeken de juiste werkruimte, gebruiker, klant/project en zo nodig taak, categorie en tijdzone. Als er meerdere plausibele projecten overblijven, laat de gebruiker kiezen. Controleer datum, start/eindtijd of duur en eventuele declarabiliteit. Onderscheid werktijd van reis- en onkostenregistratie.
- Gebruik voor hetzelfde verzoek één boeking per bedoelde regel. Controleer bestaande entries en gebruik een stabiele verzoekreferentie als de tool die ondersteunt. Lees ID en velden terug. Bij timeout of onduidelijke status: eerst lijst/record controleren, niet blind opnieuw posten. Meld een verschil of deelresultaat expliciet.
- Een uur boeken, een onkost (eventueel met bon) registreren en een periode ter goedkeuring indienen zijn aparte handelingen. Dien pas in op expliciete opdracht voor de gekozen werkruimte, periode en soort aanvraag, en alleen als de tool dit echt ondersteunt. Als de functie ontbreekt, geef de gebruiker de relevante Clockify-route en zeg wat je niet hebt verstuurd. Rond nooit claims af over vergoedingen of goedkeuring zolang alleen de registratie bevestigd is.
- Deel bij een geslaagde actie het aantal, periode, status en relevante recordreferentie. Zet geen bonnen, sleutels of privégegevens van collega’s ongevraagd in de terugkoppeling.

## Time Off
- Gebruik clockify_verlofaanvragen (vanaf, tot) voor eigen formele aanvragen, niet clockify_rapport. Gebruik clockify_verlofsaldi voor actuele saldi en beleid, clockify_verloftoekenningen voor eigen toekenningen. Een jaarfilter op verlof is geen historische peildatum voor saldo.
- Nieuwe eigen aanvraag: kies actief eigen beleid (hele dagen, halve dag alleen voor DAYS) uit de saldi, bespreek datums (inclusief), halve/hele dag en opmerking, vraag expliciete bevestiging, gebruik clockify_verlof_aanvragen met bevestigd=true. Geef de werkelijke teruggelezen status; bij onzekerheid eerst aanvragen uitlezen. Geen goedkeuring, wijziging of intrekking via MCP.
