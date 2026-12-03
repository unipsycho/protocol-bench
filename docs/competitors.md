# Protocol Bench competitor pricing and licensing

Research date: 27 Nov 2026 (America/Edmonton).  
Currency conversions use Bank of Canada daily averages for 27 Nov 2026: **USD 1 = CAD 1.4247**, **EUR 1 = CAD 1.5587**. Converted CAD figures are rounded and are for comparison only; vendors bill in the currency shown.  
Protocol Bench’s own published prices were ignored, as requested.

**Existing competitor docs on hand:** none found for Protocol Bench. Attachments in the agent store are almost all screenshots plus a TopicBench launch-draft markdown file. Workspace had prior pricing notes for MQTT *clients* and ChartBench licensing, plus an Oct 2026 note of Ignition/Cirrus Link list prices, but no Protocol Bench competitor pack.

Prices below are from vendor pages or authorized reseller stores opened this turn, unless a row is marked otherwise. Nothing was invented. “Quote only” means no public list price was found.

---

## Comparison snapshot

Closest software comps for a small-site / OEM / integrator job are **N3uron**, **OPC Router**, **Softing dataFEED**, **Ignition Edge**, **TOP Server / Kepware**, and **Cogent DataHub**. Hardware 1:1 gateways sit below that on price but not on scope. HighByte and Litmus are DataOps platforms priced like a plant project. Oilfield WITS is a different (and much more expensive) shelf.

| Product | What it is vs Protocol Bench | Price (what it buys) | Structure | License | One-line pro / con |
|---|---|---|---|---|---|
| **N3uron** | Closest modular any-to-any software: Modbus, MQTT, Sparkplug, OPC UA, DNP3, SNMP, Web Vision dashboards, Win/Linux/ARM. No dedicated CAN, WITS, LAS, or built-in file-follow/sim/MCP in the published module list. | **€800 / module** Local Tags (~CAD 1,247); **€2,400** Remote Tags. S&M renewal **€160 / €480** per year (20%). A 3-module local job (e.g. Modbus + MQTT + OPC UA) = **€2,400** (~CAD 3,741) before a dashboard module. | Per module instance, no tag/device/user limits. Volume discounts from 10 “counts”. | Perpetual, node/UID-locked. 1st year S&M included. Keeps running if S&M lapses. | **Pro:** transparent, no tag tax, Linux, published packs like yours. **Con:** cost stacks per module; oilfield/file/sim/MCP not in the standard set. |
| **OPC Router** (inray) | Visual any-to-any workflows: OPC UA/DA, MQTT, Sparkplug, REST, DBs, CSV/JSON/file, scripts. Dashboard is not the product; no WITS/LAS/CAN/sim/MCP emphasis. Win or Docker. | US/Canada list: **Standard USD 2,388/yr** (~CAD 3,402); **Enterprise USD 6,600/yr**; **Enterprise + redundancy USD 11,880/yr**. Example perpetual bundles from **USD 3,375**. Official inray site is quote-only. | Per computer (or Docker). No tag/connection limits. Subscription tiers by plug-in set, or perpetual + optional maintenance. | Subscription (must renew to keep running) or perpetual + optional S&M. | **Pro:** published US/CA subscription, file/CSV in the base, true protocol conversion. **Con:** annual rent at Standard already exceeds a mid Protocol Bench job; weaker live-panel / oilfield story. |
| **Softing dataFEED OPC Suite Extended** | Windows OPC UA/DA middleware: PLC drivers, MQTT/REST, conversion, store-and-forward. Not a multi-panel desktop hub; no WITS/LAS/CAN/MCP called out. | Reseller **€2,350** one-time, per project (~CAD 3,663) at SloopTools. Softing’s own shop is not a public price list. edgeConnector is floating “per PLC connection,” quote only. | One suite license (Extended) vs per-connection edge licenses. | Perpetual, per project (reseller). Upgrade/year sold separately. | **Pro:** one price for a broad OPC + MQTT suite, in the mid CAD 3k band. **Con:** Windows-centric; quote variability; not an oilfield/file/sim product. |
| **Ignition Edge** (Inductive Automation) | Edge IIoT gateway, unlimited devices/tags; **Edge Panel** adds a local HMI (max 2 client views). Full Ignition is a plant SCADA, not a small converter. No WITS/LAS/file-follow as a built-in pack. | **Edge IIoT USD 945** (~CAD 1,346); **Edge Panel USD 1,950** (~CAD 2,778). Full platform **USD 1,200** + modules (Perspective USD 11,225, etc.). | Per server, unlimited tags/devices. Bulk Edge discounts 5–40% by quantity. | Perpetual. Support: BasicCare 16% / TotalCare 20% / PriorityCare 24% of retail, annual. Major upgrade without support = 65% of current retail. | **Pro:** famous brand, clear unlimited-tag edge price, Panel includes visualization. **Con:** Edge is a limited Ignition subset (no DB, one project); full SCADA money starts well above small-site work. |
| **Cirrus Link MQTT modules** | Ignition add-ons (Transmission, Engine, Distributor, Recorder, cloud injectors). Not a standalone multi-protocol hub. | **Enterprise Integration Suite USD 4,100** (~CAD 5,841) includes MQTT Engine + Transmission + Kafka + Mongo (confirmed on IA suite page 27 Nov 2026). Individual list prices last confirmed on the official IA price list on 23 Oct 2026 (line items did not render in the 27 Nov static fetch): Transmission USD 1,550; Engine USD 2,150; Distributor USD 3,350; Recorder USD 10,950; AWS/Azure injectors USD 4,175 each. | Per Ignition server, unlimited tags. | Perpetual Ignition modules + same support % as above. | **Pro:** the MQTT standard inside Ignition plants. **Con:** you already need Ignition; a Sparkplug path alone can exceed USD 4k. |
| **TOP Server** (Software Toolbox; Kepware-derived) | Windows OPC UA/DA server, huge driver list, MQTT *client*, Advanced Simulator, WITS Level 0, SNMP/DNP3 in premium suites. No Linux desktop hub, no LAS file-follow, no MCP, limited live “panel” UI. | **Manufacturing Suite USD 1,840/yr** (~CAD 2,621) subscription, 100+ drivers incl. Modbus + MQTT Client + simulator. **Advanced Manufacturing USD 3,360/yr** (~CAD 4,787) adds DNP3, SNMP, Oil & Gas drivers, link-tags, ODBC logger. **Modbus Suite USD 2,098** perpetual (~CAD 2,989). **WITS Suite USD 4,623** perpetual (~CAD 6,586). **Oil & Gas Suite USD 13,410** perpetual (~CAD 19,105). Shop prices include 1 year license maintenance; a required first-year Support Agreement is added at checkout (amount not shown on the product page). | Per computer, by driver or suite. No tag/device/client limits on standard licenses (some premium drivers are device-capped). | Perpetual or subscription (Manufacturing / Advanced Manufacturing are subscription-only). Node-locked to one PC. | **Pro:** the published US/CA shelf price for “Kepware-class” software, including a rare public **WITS** number. **Con:** Windows only; WITS alone is ~CAD 6.6k; MQTT is client-in-suite, not a full any-to-any hub with dashboards. |
| **Kepware Server / KEPServerEX** (PTC / Velotic) | Same class as TOP Server: 100+ drivers, OPC UA/DA, optional IoT Gateway (MQTT/REST). Kepware Edge is a separate, typically quote-based edge product. Windows. | No official public US list from PTC. EU reseller (ex VAT): **Manufacturing Suite €1,573/yr** (~CAD 2,452); **Advanced Manufacturing Suite €2,990/yr** (~CAD 4,661). IoT Gateway 1–500 tags **€594/yr** (~CAD 926) at FOXON — this add-on *is* tag-tiered. Perpetual still exists; vendor has been steering toward subscription. | Per driver / industry suite, not by tag (except IoT Gateway and similar plug-ins). Per computer. | Perpetual (S&M optional after year 1) or annual subscription (includes support; expires if unpaid). Kepware Edge: **quote only** (PTC licensing docs discuss tag-band subscriptions; no public list found). | **Pro:** the plant-standard connectivity server. **Con:** official US price is a quote; MQTT often a paid, tag-tiered plug-in; priced and packaged for plants, not a handful of ports. |
| **Cogent DataHub** (Skkynet) | Strong any-to-any plus tunneling, logging, optional WebView HMI, Sparkplug, broker. Closest “hub + visualization” commercial peer. Windows. No WITS/LAS/CAN emphasis. | US/CA reseller: **Lite USD 328.90/mo or USD 3,946.80 / 12 months** (~CAD 5,623/yr). Lite = OPC DA/UA, Modbus TCP, bridging, logging, Influx, Excel/DDE — **no MQTT**. MQTT, broker, tunnel, REST are **Foundation** (price not published). Scale is the full set (also quote). Azure usage pricing is public but is a cloud service, not the on-prem SKU. | Per computer, by feature pack / add-ons / link licenses. Subscription plan has a **24-month minimum** then annual auto-renew. | Subscription (support included) or perpetual by quote. | **Pro:** real aggregation, bi-directional bridging, optional web HMI. **Con:** Lite has no MQTT; a Protocol Bench-like MQTT + dashboard job is Foundation/Scale and quote-only, and Lite alone is already ~CAD 5.6k/yr. |
| **Matrikon OPC** (Honeywell) | Per-protocol OPC servers (Modbus, etc.) and tunnellers. Not a multi-protocol hub with dashboards/sim/WITS packs. Windows, per PC. | Store listings for individual servers commonly **USD 1,195** (~CAD 1,703) per PC (a store cart for a single-server SKU showed this figure). The Modbus *product* page itself did not display a price in the fetch, so treat **USD 1,195 as typical store, not a confirmed Modbus SKU**. Tunneller/other products vary (quote or store). | Per PC, per product. One year support typically bundled on store purchases. | Perpetual, software license file, per PC. | **Pro:** known brand, simple one-protocol buy around the low-USD-1k mark. **Con:** you buy another server for the next protocol; not any-to-any with live panels. |
| **HighByte Intelligence Hub** | Industrial DataOps: model, contextualize, MQTT/UNS, REST, PI, **MCP services**. Overkill vs a small converter; no WITS/LAS focus. | Official: **Professional USD 18,500/yr** per factory (~CAD 26,357); Factory Starter Pack **USD 50,000/yr** (3 factories + central config); Data Center Starter Pack **USD 65,000/yr**; Enterprise quote. 2-hour resettable trial; 30-day trial by request. | Annual subscription per factory/site (unlimited models, pipelines, installs at that site). | Subscription; includes support and upgrades for the term. | **Pro:** published enterprise price, includes MCP. **Con:** an order of magnitude above small-site money. |
| **Litmus Edge** | Edge platform: 250+ drivers, OPC UA server, workflows, storage, optional Sparkplug (Growth), UNS add-on, AI/ML in higher tiers. Plant IIoT, not a desktop protocol bench. | Official: **Foundation starts at USD 1,500/month** (~CAD 2,137/mo, ~CAD 25,645/yr). Growth, Scale, and UNS add-on are contact/quote. | Starts per site / month. Docs describe node-locked and site licenses (device/tag limits can apply on some SKUs). | Subscription; typically node-locked or site, often annual. | **Pro:** broad connectors and a real edge runtime. **Con:** entry is already ~USD 18k/yr; not a credit-card converter. |
| **Integration Objects** (SIOTH) | OPC UA wrappers, proxies, tunnellers. Point solutions, not a multi-protocol dashboard hub. | **Quote only.** Licensing is per machine / selected feature (DA, HDA, AE, etc.); no tag limit stated on product FAQ. 30-day eval. | Per machine, per feature. | Perpetual (typical for this class); confirm on quote. | **Pro:** useful OPC Classic-to-UA shim. **Con:** not a competitor on scope; no public price. |
| **Node-RED** | Free flow tool: community nodes for Modbus, MQTT, OPC UA, dashboards, file watch. You assemble the gateway yourself. | **Free.** | Your time, hosting, and maintenance. | Open source, Apache-2.0. | **Pro:** the default DIY alternative your page already positions against. **Con:** no vendor support, quality varies by node, not a supported oilfield product. |
| **FlowFuse** | Commercial Node-RED (Cloud or self-hosted) with certified OT nodes (Modbus, OPC UA, etc.), fleet management, dashboards, MCP-for-flows. | **Quote only** as of Nov 2026 (Edge / Hub / Fleet; “Contact us”). Older Starter/Pro/Team list prices were withdrawn; existing plans run to 31 Mar 2027. | By product and usage; volume discounts mentioned, not published. | Subscription, cloud or self-hosted. | **Pro:** the supported path out of raw Node-RED. **Con:** no public number to price against; aimed at fleets, not a one-box protocol hub. |
| **Hardware gateways** (HMS Anybus, Moxa MGate, Red Lion DA/FlexEdge) | One box, usually one protocol pair (e.g. serial → Modbus TCP). No multi-hub routing, no LAS/WITS suite, no sim, no MCP, limited or no desktop panels. | Distributor street prices (not official vendor lists): **Anybus Communicator ABC3028-A ~USD 920** (~CAD 1,311); **Red Lion DA10D ~USD 864–943** (~CAD 1,231–1,344). Moxa MGate serial/Modbus units are commonly listed in a roughly **USD 400–1,300** band — confirm the exact SKU at a distributor; no official HMS/Moxa/Red Lion list was published. | Per box. Fixed firmware/protocol pair (some Red Lion/FlexEdge models are more flexible). | Hardware purchase; firmware licenses may be bundled or paid add-ons depending on model. | **Pro:** simple, rugged, known on a skid. **Con:** you stack boxes as protocols grow; software like Protocol Bench is the escape from that stack. |
| **Oilfield WITS tools** (Petrolink PowerCollect; Pason EDR / NOV RigSense as sources) | Petrolink PowerCollect: WITS (serial/TCP/files) → WITSML. Pason EDR and NOV RigSense are wellsite systems that *speak* WITS, not products you buy as a generic converter. | Petrolink, Pason, NOV: **quote only** (enterprise oilfield). The only public WITS *converter* price found is **TOP Server WITS Suite USD 4,623** perpetual (see above), or the **USD 13,410** Oil & Gas Suite that includes WITS + flow-computer drivers. | Enterprise contract, or TOP Server per-PC suite. | Vendor contract / TOP Server perpetual. | **Pro:** Protocol Bench’s built-in WITS + LAS + file-follow is rare at any public price. **Con:** you are not displacing a Pason/NOV contract; you are undercutting the USD 4.6k–13k OPC-WITS shelf and custom scripts. |
| **Simulators** (adjacent) | TOP Server “Advanced Simulator” ships inside the Manufacturing Suite. Spark Industrial **SparkSim** (Sparkplug/Modbus/OPC UA field sim) is trial/quote. Separate MQTT load sims (Bevywise, MIMIC) are a different job. | Simulator-only list prices were not the focus; SparkSim is **quote/trial**. Bevywise IoT Simulator perpetual starts at **USD 599** (from an earlier official price page, 23 Oct 2026 notes — re-verify if you productize sim as a standalone). | Usually a separate SKU or included in a suite. | Varies. | **Pro:** built-in generated/simulated data is uncommon in mid-priced gateways. **Con:** plants with a real OPC server may already have a sim driver. |

---

## Pricing patterns in this market

1. **No tag tax is already a selling point at the mid tier — but not universal.** N3uron, Ignition, OPC Router, TOP Server standard drivers, Softing’s suite, and HighByte do not charge per tag. Kepware’s **IoT Gateway** still does (tag bands). Some Litmus SKUs can. Do not introduce tag counts.

2. **The real meter is “what you turn on.”** Drivers, modules, plug-ins, or feature packs. That matches Protocol Bench’s protocol-pack idea and is how buyers already budget.

3. **Perpetual + 16–20% annual maintenance** is still the language of OT (Ignition 16/20/24%, N3uron 20%, TOP Server/OPC Router perpetual with optional S&M). **Subscription that dies if unpaid** is how Kepware Manufacturing, TOP Server Manufacturing, OPC Router Standard, DataHub, HighByte, and Litmus increasingly sell.

4. **Published small-site / edge bands** (one install, a few protocols, 27 Nov 2026):

   | Band | What buyers pay | Examples |
   |---|---|---|
   | DIY | CAD 0 + labour | Node-RED |
   | Hardware 1:1 box | ~CAD 600–1,900 per pair | Moxa / Anybus / Red Lion street prices |
   | Single-protocol software | ~CAD 1,700–3,000 perpetual | Matrikon-class ~USD 1,195; TOP Server Modbus USD 2,098 |
   | **Multi-protocol edge / converter (your shelf)** | **~CAD 1,300–4,800 year-1** | Ignition Edge IIoT/Panel USD 945 / 1,950; N3uron 2–3 modules €1,600–2,400; Softing €2,350; TOP Server Mfg USD 1,840/yr; OPC Router Standard USD 2,388/yr |
   | Full hub + MQTT + HMI | CAD 5,600+/yr or quote | DataHub Lite (no MQTT) USD 3,947/yr; Foundation/Scale quote |
   | Oilfield WITS software | **~CAD 6,600 perpetual just for WITS**; ~CAD 19,000 for a full O&G driver suite; majors are quote-only | TOP Server WITS / Oil & Gas; Petrolink |
   | Plant DataOps | CAD 25,000+/yr | HighByte USD 18,500/yr; Litmus from USD 1,500/mo |

5. **Windows-only plant servers still dominate the mid shelf.** Linux + always-on service + a desktop panel is a real gap versus Kepware, TOP Server, Softing, Matrikon, and DataHub.

6. **WITS/LAS + file-follow + simulation + MCP in one license is not how the mid market packages things.** HighByte has MCP at USD 18,500/yr. TOP Server sells WITS at USD 4,623 by itself. That gap is your sharpest pricing lever, especially for frac/oilfield data teams.

---

## Where Protocol Bench could sit (suggestions only)

These are suggested options for you to choose among, not a recommended “official” price. They are set from the published bands above, not from the figures on your product page.

A defensible home is the **multi-protocol edge / converter** band: cheaper than a 3-module N3uron job, cheaper than OPC Router Standard or DataHub Lite, in the same conversation as Ignition Edge Panel, and dramatically cheaper than any public WITS SKU. Charge **per protocol (or a simple bundle), never per tag**, and sell a **visible cap** so the “plant-server price tag” objection dies in the first sentence.

### Option A — Perpetual, pack-priced, with a hard cap *(best default for your buyers)*

- **CAD 1,495** base: always-on service + desktop UI + **two** protocol packs.
- **CAD 395** per extra pack.
- **Cap CAD 3,495** per installation for every pack (13 packs).
- Optional **Support & updates CAD 20% / year** of what was paid (in line with N3uron / Ignition TotalCare). License keeps running if support lapses.
- One license per machine; credit-card purchase.

**Why this level:** Year-1 for a typical 3–4 pack job (base + 1–2 packs) is CAD 1,890–2,285, under a 3-module N3uron purchase (~CAD 3,741) and under OPC Router Standard (~CAD 3,402/yr). The all-in cap (~USD 2,450) still sits below Softing Extended, below Edge Panel + anything extra, and is **about half** of TOP Server WITS alone (~CAD 6,586).

- **Pros:** Matches OT “buy it once, leave it on the trailer” habit; pack story is already how Kepware/N3uron are sold; the cap is a clean competitive weapon; support attach is familiar.
- **Cons:** Lower recurring revenue unless support attach is high; you must define what a “pack” is so a buyer cannot argue MQTT and Sparkplug should be one pack if you sell them as two.

### Option B — Annual subscription, lower entry, same cap logic

- **CAD 895 / year** base (two packs), **CAD 175 / year** per extra pack.
- **Cap CAD 1,995 / year** for all packs, support and updates included.
- Stops running if the subscription lapses (same as TOP Server Manufacturing, OPC Router, DataHub).

**Why this level:** Year-1 undersells TOP Server Manufacturing (CAD 2,621/yr) and OPC Router Standard. Easier “OPEX” sale to IT-ish buyers and OEMs who already rent Kepware.

- **Pros:** Lower signature; upgrades included; closer to where the mid market is being pushed.
- **Cons:** A poor fit for wellsite/frac and many OEMs who will not accept a converter that bricks when a renewal is missed; you will be asked for a perpetual escape hatch anyway (offer Option A as that hatch).

### Option C — Two SKUs, all protocols in each, no pack math *(simplest oilfield wedge)*

- **Protocol Bench Standard — CAD 1,795** perpetual: all industrial packs (Modbus, MQTT/Sparkplug, OPC UA, DNP3, SNMP, CAN, WebSocket, serial, file-follow, MCP, sim, dashboards).
- **Protocol Bench Oilfield — CAD 2,495** perpetual: Standard plus **WITS + LAS**.
- Optional 20% annual support, as in Option A.
- Or a single **CAD 2,495** SKU with everything, if you do not want two prices.

**Why this level:** Removes pack configuration from the checkout. The Oilfield SKU is still **well under half** of the only public WITS converter price, and it includes dashboards, simulation, file-follow, and Linux, which that WITS suite does not. Standard still sits in the Ignition Edge Panel / Softing / 2–3 module N3uron conversation without nickel-and-diming MQTT.

- **Pros:** Fast to buy and to explain; strongest story against TOP Server WITS and against a stack of hardware boxes; less discounting at the cap.
- **Cons:** A two-protocol OEM job pays more than in Option A; some manufacturing buyers may flinch if they only wanted Modbus→MQTT and see CAD 1,795.

**Practical recommendation if you only pick one structure:** ship **Option A**, and publish the Oilfield-style cap as the headline (“never more than CAD 3,495 per install, including WITS and LAS”). Add a subscription twin (Option B) later if channel partners ask for OPEX.

---

## Source URLs (opened or verified 27 Nov 2026 unless noted)

- N3uron pricing: https://n3uron.com/pricing-modules-eu/
- N3uron licensing docs: https://docs.n3uron.com/docs/platform-licensing
- N3uron modules: https://n3uron.com/iiot-platform-modules/
- Software Toolbox N3uron subscription (US reseller, alternative commercial offer): https://softwaretoolbox.com/dataops/n3uron
- Ignition Edge pricing: https://inductiveautomation.com/pricing/edge
- Ignition full price list: https://inductiveautomation.com/pricing/list
- Ignition Enterprise Integration Suite: https://inductiveautomation.com/pricing/solution-suites/enterprise-integration
- Cirrus Link modules: https://cirrus-link.com/mqtt-modules/
- HighByte pricing: https://www.highbyte.com/pricing
- HighByte FAQs: https://www.highbyte.com/intelligence-hub/faqs
- HighByte AWS Marketplace (Professional USD 18,500 / site / year): https://aws.amazon.com/marketplace/pp/prodview-xgrwamplfankq
- Litmus pricing: https://litmus.io/pricing
- Softing Extended (SloopTools reseller): https://store.slooptools.com/addon/datafeed-opc-suite-extended
- Softing product page: https://industrial.softing.com/products/opc-opc-ua-software-platform/opc-server-middleware/datafeed-opc-suite-extended.html
- TOP Server licensing overview: https://softwaretoolbox.com/top-server/pricing-and-ordering
- TOP Server Manufacturing Suite: https://shop.softwaretoolbox.com/TOP-Server-Manufacturing-Suite-1-year-Subscription
- TOP Server Advanced Manufacturing Suite: https://shop.softwaretoolbox.com/TOP-Server-Advanced-Manufacturing-Suite-1-year-Subscription
- TOP Server Modbus Suite: https://shop.softwaretoolbox.com/Modbus-Suite-TOP-Server-1-Year-Support-Maintenance-Agreement
- TOP Server WITS Suite: https://shop.softwaretoolbox.com/WITSWellsite-Information-Transfer-Specification-Suite-TOP-Server-1-Year-Supt-Maintenance-Agreement
- TOP Server Oil & Gas Suite: https://shop.softwaretoolbox.com/Oil-and-Gas-TOP-Server-Suite-1-Year-Support-Maintenance-Agreement
- Kepware EU Manufacturing Suite: https://kepware-opc.cz/en/ovladace/single-opc-drivers/manufacturing-suite/
- Kepware EU Advanced Manufacturing / IoT Gateway: https://eshop.foxon.eu/kepware-kepserverex-opc and https://eshop.foxon.eu/p/kepware-server-advanced-manufacturing-suite
- FOXON IoT Gateway 1–500 tags: https://eshop.foxon.eu/p/iot-gateway-mqtt-rest-plugin-for-opc-ua-da-server-kepserverex-kepware
- Kepware licensing explainer (structure, May 2026; not a price list): https://www.alliedsolutionsglobal.com/en/news/kepware-pricing-2026-kepserverex-licensing-guide
- Cogent DataHub how to purchase (packs, no dollars): https://cogentdatahub.com/purchasing/
- Cogent DataHub subscription terms (24-month minimum): https://cogentdatahub.com/purchasing/software-subscription-plan/
- Cogent DataHub US/CA prices: https://softwaretoolbox.com/dataops/cogent-datahub
- OPC Router official licensing (no euros/dollars): https://www.opc-router.com/licences-and-costs/
- OPC Router US/CA prices: https://softwaretoolbox.com/opc-router/pricing-and-ordering
- Matrikon licensing: https://www.matrikonopc.com/main/licensing.aspx
- Matrikon Modbus product (no price on page): https://www.matrikonopc.com/opc-drivers/1603/index.aspx
- FlowFuse pricing: https://flowfuse.com/pricing/
- Integration Objects: https://integrationobjects.com/faq
- Petrolink acquisition/aggregation: https://www.petrolink.com/acquisition-and-aggregation/
- Anybus ABC3028-A product: https://www.hms-networks.com/p/abc3028-a-anybus-communicator-serial-master-to-modbus-tcp-slave
- FX: Bank of Canada Valet, series FXUSDCAD and FXEURCAD, 27 Nov 2026

**Not used as current prices:** older Kepware USD PDFs (e.g. INEE) and third-party blogs that were not reconciled to a live store page this turn.
