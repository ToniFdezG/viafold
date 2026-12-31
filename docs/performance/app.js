"use strict";

const repo = "https://github.com/ToniFdezG/viafold";
const byId = id => document.getElementById(id);
const value = id => byId(id).value;
const controls = ["service", "operation", "run", "baseline", "metric"];
const roles = { previous: "Previous commit", release: "Stable release", control: "Same build" };
const ops = { matrix: "Matrix", depart: "Depart at", arrive: "Arrive by" };
const services = { scheduled: "Scheduled", frequency: "With frequencies" };
const metrics = {
    stream_p50_ms: ["CLI warm p50", "ms"],
    stream_p95_ms: ["CLI warm p95", "ms"],
    stream_cpu_total_s: ["CLI CPU", "ms", 1000],
    stream_peak_rss_mib: ["Peak CLI RSS", "MiB"],
    warm_p50_ms: ["HTTP warm p50", "ms"],
    warm_p95_ms: ["HTTP warm p95", "ms"],
    warm_requests_per_s: ["HTTP throughput", "req/s"],
    child_cpu_total_s: ["Server CPU", "ms", 1000],
    child_peak_rss_mib: ["Peak server RSS", "MiB"],
    launch_to_listening_ms: ["Start and load", "ms"],
    first_request_ms: ["First request", "ms"],
    build_ms: ["Graph build", "ms"],
    build_cpu_ms: ["Build CPU", "ms"],
    build_rss_mib: ["Peak build RSS", "MiB"],
    graph_file_bytes: ["Graph size", "KiB", 1 / 1024],
};
const outcomes = {
    matched: "All responses match",
    lost: "Reachable results lost",
    changed: "Responses changed",
    graph: "Responses match but graph bytes differ",
    failed: "Incomplete measurement",
    unstable: "Repeated answers or graph bytes disagree",
};
const cache = new Map();
const keyOf = item => `${item.run}-${item.attempt}`;
const short = sha => sha.slice(0, 7);
const stamp = date => date.slice(0, 16).replace("T", " ");
const jsonPath = key => `runs/${key}.json`;
let runs = [];
let revision = 0;
let plot = [];

function element(tag, text, cls) {
    const node = document.createElement(tag);
    if (text !== undefined) node.textContent = text;
    if (cls) node.className = cls;
    return node;
}

function svg(tag, attributes) {
    const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
    for (const [k, v] of Object.entries(attributes)) node.setAttribute(k, v);
    return node;
}

function link(node, label, href) {
    node.textContent = label;
    if (href) node.href = href;
    else node.removeAttribute("href");
    return node;
}

function number(x) {
    return x.toLocaleString("en-US", { maximumFractionDigits: x < 10 ? 3 : 2 });
}

function format(x, key) {
    const [, unit, scale = 1] = metrics[key];
    return `${number(x * scale)} ${unit}`;
}

function mark(g, x, y, side) {
    g.append(
        side === "base"
            ? svg("rect", { x: x - 4, y: y - 4, width: 8, height: 8 })
            : svg("circle", { cx: x, cy: y, r: 4.5 })
    );
}

function rangeChart(metric, key) {
    const graph = svg("svg", { role: "img" });
    const max = Math.max(metric.baseline[2], metric.candidate[2]);
    const description = [];
    for (const [field, side, y] of [
        ["baseline", "base", 6],
        ["candidate", "now", 18],
    ]) {
        const values = metric[field];
        const label = field + " " + values.map(v => format(v, key)).join(" / ");
        description.push(label);
        const group = svg("g", { class: side });
        const scale = v => 2 + (96 * v) / max + "%";
        group.append(
            svg("line", { x1: "2%", x2: "98%", y1: y, y2: y, class: "grid" }),
            svg("line", { x1: "2%", x2: scale(values[1]), y1: y, y2: y, class: "bar" }),
            svg("line", { x1: scale(values[0]), x2: scale(values[2]), y1: y, y2: y })
        );
        for (const limit of [values[0], values[2]]) {
            group.append(svg("line", { x1: scale(limit), x2: scale(limit), y1: y - 3, y2: y + 3 }));
        }
        if (side === "now") group.append(svg("circle", { cx: scale(values[1]), cy: y, r: 4 }));
        else
            group.append(
                svg("rect", {
                    x: scale(values[1]),
                    y: y - 4,
                    width: 8,
                    height: 8,
                    transform: "translate(-4,0)",
                })
            );
        graph.append(group);
    }
    graph.setAttribute("aria-label", description.join(". "));
    const title = svg("title", {});
    title.textContent = description.join(". ");
    graph.prepend(title);
    return graph;
}

function change(pct) {
    if (pct === null) return "—";
    const rounded = Number(pct.toFixed(2));
    return (rounded > 0 ? "+" : "") + rounded.toFixed(2) + "%";
}

function legacyPeak(report) {
    return report.host.system === "Linux" && report.suite.protocol === 1;
}

// The original JSON stays downloadable. The display copy must never feed
// an inherited peak into the table, historical plot or advisory signals.
function withholdPeaks(report) {
    for (const service of Object.values(report.results)) {
        for (const workload of Object.values(service)) {
            for (const row of Object.values(workload)) {
                if (!row.metrics) continue;
                delete row.metrics.child_peak_rss_mib;
                delete row.metrics.build_rss_mib;
                row.signals = row.signals.filter(key => key in row.metrics);
            }
        }
    }
}

function comparison(row) {
    const body = document.querySelector("#metrics tbody");
    body.replaceChildren();
    byId("measurements").hidden = !row.metrics;
    if (!row.metrics) return;
    for (const [key, [label, unit, scale = 1]] of Object.entries(metrics)) {
        const metric = row.metrics[key];
        if (!metric) continue;
        const tr = element("tr");
        const th = element("th", label);
        th.scope = "row";
        th.append(element("small", unit));
        tr.append(th);
        for (const [lo, mid, hi] of [metric.baseline, metric.candidate]) {
            const td = element("td", number(mid * scale));
            if (byId("ranges").checked)
                td.append(element("small", `${number(lo * scale)} – ${number(hi * scale)}`));
            tr.append(td);
        }
        const delta = element("td", change(metric.change_pct));
        if (row.signals.includes(key)) delta.append(element("small", "Review", "signal"));
        const chart = element("td", undefined, "plot");
        chart.append(rangeChart(metric, key));
        tr.append(delta, chart);
        body.append(tr);
    }
}

function inspect(report) {
    const list = byId("exceptions");
    list.replaceChildren();
    let total = 0;
    let warnings = 0;
    for (const [service, queries] of Object.entries(report.results)) {
        for (const [op, entries] of Object.entries(queries)) {
            for (const [role, row] of Object.entries(entries)) {
                total++;
                if (row.status === "matched" && !row.signals.length) continue;
                warnings++;
                const label = row.status === "matched" ? "Cost signal" : outcomes[row.status];
                const action = element(
                    "button",
                    `${services[service]} · ${ops[op]} · ${roles[role]} · ${label}`
                );
                action.onclick = () => {
                    byId("service").value = service;
                    byId("operation").value = op;
                    byId("baseline").value = role;
                    update();
                };
                list.append(action);
            }
        }
    }
    byId("checks").hidden = !warnings;
    byId("allChecks").textContent = `Review ${warnings} of ${total} comparisons in this run`;
}

function quality(row, report, op) {
    const c = row.coverage;
    const ok = row.status === "matched";
    byId("quality").classList.toggle("problem", !ok);
    byId("verdict").textContent = outcomes[row.status];
    let detail = "";
    if (c) {
        const unit = op === "matrix" ? "cells" : "journeys";
        const counts = `${number(c.candidate)} of ${number(c.total)} ${unit} reachable`;
        const estimated = op === "matrix" ? "" : ` · ${c.candidate_estimated} estimated`;
        detail =
            counts + estimated + ` · ${c.lost} lost · ${c.gained} gained · ${c.changed} changed`;
        if (c.responses) detail += ` · ${c.responses} different responses`;
    } else if (row.failures) {
        detail = `${row.failures} failed launches during ${row.stages.join(", ")}. Reachability is unknown.`;
    }
    byId("coverage").textContent = detail;
    let note = "";
    if (!ok) note = "Relative performance is withheld until this difference is understood.";
    else if (!row.calibrated) note = "Incomplete self-comparison. No timing signals are available.";
    else if (row.signals.length) {
        const names = row.signals.map(k => metrics[k][0]).join(", ");
        note = `Review ${names}. Every pair exceeded the variation in the self-comparison.`;
    }
    byId("review").textContent = note;
    inspect(report);
}

function showReport(report) {
    const baseline = value("baseline");
    const op = value("operation");
    const row = report.results[value("service")][op][baseline];
    const base = report.builds[baseline === "control" ? "current" : baseline];
    const head = report.builds.current;
    const old = baseline === "release" ? report.tag : short(base.commit);
    link(byId("current"), short(head.commit), repo + "/commit/" + head.commit);
    link(byId("old"), old, repo + "/commit/" + base.commit);
    link(byId("actions"), report.url ? "View run ↗" : "Local run", report.url);
    link(byId("download"), "Download JSON ↓", jsonPath(keyOf(report)));
    byId("download").hidden = false;
    const s = report.suite;
    const calls = s.requests * s.passes;
    const cli = s.protocol >= 2 ? "1 CLI client · " : "";
    const count = `${s.pairs} pairs · ${cli}${s.clients} HTTP clients · ${calls} warm requests per launch`;
    byId("design").textContent = count + " · " + stamp(report.started) + " UTC";
    byId("memoryNote").hidden = !legacyPeak(report);
    quality(row, report, op);
    comparison(row);
    const h = report.host;
    byId("hardware").textContent =
        `${h.cpu} · ${h.cpus} logical CPUs · ${h.system} ${h.arch} · Series ${short(report.series)}`;
    const details = byId("metadata");
    details.replaceChildren();
    function entry(name, text) {
        details.append(element("dt", name), element("dd", text));
    }
    entry("Run", report.run ? "#" + report.run + " · attempt " + report.attempt : "Local run");
    entry("Machine", `${h.kernel} · ${number(h.memory_mib)} MiB · Python ${h.python}`);
    entry(
        "Protocol",
        `v${s.protocol} · seed ${s.seed} · ${s.requests} requests × ${s.passes} warm passes`
    );
    for (const [role, build] of Object.entries(report.builds)) {
        entry(
            role === "release" ? report.tag : role,
            `${build.commit} · Viafold ${build.version} · Rust ${build.rustc}`
        );
        entry("Executable SHA-256", build.sha256);
    }
    for (const [name, hash] of Object.entries(s.inputs[value("service")])) entry(name, hash);
    entry("Requests SHA-256", s.requests_sha256[op]);
    entry("Series SHA-256", report.series);
    byId("report").hidden = false;
}

function drawPlot() {
    const box = byId("history");
    box.replaceChildren();
    const valid = plot.filter(p => p.metric);
    if (!valid.length || !box.parentElement.clientWidth) return;
    const width = box.parentElement.clientWidth;
    const key = value("metric");
    const high =
        Math.max(...valid.flatMap(p => [p.metric.candidate[2], p.metric.baseline[2]])) * 1.12;
    const graph = svg("svg", {
        viewBox: `0 0 ${width} 212`,
        role: "img",
        "aria-label":
            metrics[key][0] + " for each matched run, oldest first. Values are listed below.",
    });
    const axis = width < 480 ? 72 : 98;
    const step = (width - axis - 12) / plot.length;
    const y = v => 180 - (168 * v) / high;
    function label(x, y, text, anchor) {
        const node = svg("text", { x, y, "text-anchor": anchor });
        node.textContent = text;
        graph.append(node);
    }
    for (let k = 0; k <= 4; k++) {
        const v = (k / 4) * high;
        graph.append(svg("line", { class: "grid", x1: axis, x2: width - 1, y1: y(v), y2: y(v) }));
        label(axis - 9, y(v) + 4, number(v * (metrics[key][2] || 1)), "end");
    }
    for (const [i, p] of plot.entries()) {
        const x = axis + (i + 0.5) * step;
        const every = Math.max(1, Math.ceil(72 / step));
        if ((plot.length - i - 1) % every === 0) label(x, 202, short(p.commit), "middle");
        if (p.key === value("run"))
            graph.append(
                svg("line", {
                    x1: x,
                    x2: x,
                    y1: 8,
                    y2: 180,
                    class: "grid",
                    "stroke-dasharray": "3 3",
                })
            );
        if (p.release) {
            const flag = svg("line", { class: "release", x1: x, x2: x, y1: 1, y2: 11 });
            const title = svg("title", {});
            title.textContent = "Release " + p.release;
            flag.append(title);
            graph.append(flag);
        }
        if (!p.metric) continue;
        for (const [field, side, offset] of [
            ["baseline", "base", -1],
            ["candidate", "now", 1],
        ]) {
            const px = x + offset * Math.min(step * 0.2, 10);
            const [lo, mid, hi] = p.metric[field];
            const group = svg("g", { class: side });
            const title = svg("title", {});
            title.textContent = `${short(p.commit)} · ${field} · ${format(mid, key)}`;
            group.append(title, svg("line", { x1: px, x2: px, y1: y(lo), y2: y(hi) }));
            mark(group, px, y(mid), side);
            graph.append(group);
        }
    }
    box.append(graph);
}

function showHistory(reports, total) {
    const key = value("metric");
    const table = document.querySelector("#timeline tbody");
    table.replaceChildren();
    plot = [];
    for (const item of reports) {
        const row = item.results[value("service")][value("operation")][value("baseline")];
        const sha = item.builds.current.commit;
        const metric = row.status === "matched" ? row.metrics[key] : null;
        plot.unshift({
            commit: sha,
            key: keyOf(item),
            metric,
            release: item.builds.release.commit === sha ? item.tag : null,
        });
        const tr = element("tr");
        if (keyOf(item) === value("run")) tr.setAttribute("aria-current", "true");
        const date = element("th");
        date.scope = "row";
        const action = element("button", stamp(item.started));
        action.onclick = () => {
            byId("run").value = keyOf(item);
            update();
        };
        date.append(action);
        const commit = element("td");
        commit.append(link(element("a"), short(sha), repo + "/commit/" + sha));
        const tag = element("td");
        tag.append(link(element("a"), item.tag, repo + "/releases/tag/" + item.tag));
        if (item.builds.release.commit === sha) tag.append(element("small", "Release"));
        tr.append(date, commit, tag);
        for (const side of ["baseline", "candidate"])
            tr.append(element("td", metric ? format(metric[side][1], key) : "—"));
        tr.append(element("td", row.status === "matched" ? "Match" : outcomes[row.status]));
        for (const [i, cell] of [...tr.children].entries()) {
            cell.dataset.label =
                document.querySelector("#timeline thead tr").children[i].textContent;
        }
        table.append(tr);
    }
    drawPlot();
    byId("scope").textContent =
        `Showing ${reports.length} of ${total} runs in this series up to the selected run. The chart uses matched pairs only. A tick above the plot marks a release. Select an earlier run to look further back.`;
}

async function read(path) {
    const response = await fetch(path, { cache: "no-cache" });
    if (!response.ok) throw new Error("Report unavailable");
    return response.json();
}

function load(item) {
    const key = keyOf(item);
    if (cache.has(key)) return cache.get(key);
    if (cache.size >= 32) cache.delete(cache.keys().next().value);
    const pending = read(jsonPath(key))
        .then(data => {
            if (
                data.schema !== 1 ||
                keyOf(data) !== key ||
                data.series !== item.series ||
                data.builds.current.commit !== item.commit
            )
                throw new Error("Mismatched report");
            if (legacyPeak(data)) withholdPeaks(data);
            return data;
        })
        .catch(err => {
            cache.delete(key);
            throw err;
        });
    cache.set(key, pending);
    return pending;
}

function fail() {
    byId("report").hidden = byId("download").hidden = true;
    byId("loading").hidden = false;
    byId("loading").textContent =
        "The report could not be loaded. Retry this page or use All data to inspect the archive.";
}

async function update() {
    const ticket = ++revision;
    const pos = runs.findIndex(r => keyOf(r) === value("run"));
    const selected = runs[pos];
    byId("loading").hidden = false;
    byId("report").hidden = byId("download").hidden = true;
    byId("loading").textContent = "Reading measurements…";
    try {
        const data = await load(selected);
        if (ticket !== revision) return;
        byId("loading").hidden = true;
        for (const option of byId("metric").options) {
            const key = option.value;
            option.disabled =
                (data.suite.protocol === 1 && key.startsWith("stream_")) ||
                (legacyPeak(data) && key.endsWith("_rss_mib"));
            option.hidden = option.disabled;
        }
        if (byId("metric").selectedOptions[0]?.disabled) byId("metric").value = "warm_p95_ms";
        const params = new URLSearchParams(controls.map(id => [id, value(id)]));
        history.replaceState(null, "", "?" + params.toString());
        showReport(data);
    } catch {
        if (ticket === revision) fail();
        return;
    }
    const state = byId("historyState");
    const compatible = runs.slice(pos).filter(r => r.series === selected.series);
    const windowSize = 16;
    state.textContent = "Loading earlier runs…";
    plot = [];
    byId("history").replaceChildren();
    document.querySelector("#timeline tbody").replaceChildren();
    byId("scope").textContent = "";
    try {
        const records = await Promise.all(compatible.slice(0, windowSize).map(load));
        if (ticket !== revision) return;
        showHistory(records, compatible.length);
        state.textContent = "";
    } catch {
        if (ticket === revision)
            state.textContent =
                "Some earlier reports are unavailable. The comparison above is complete.";
    }
}

async function start() {
    runs = await read("index.json");
    if (!runs.length) throw new Error("Empty archive");
    const params = new URLSearchParams(location.search);
    for (const r of runs) {
        const title = `${stamp(r.started)} · ${short(r.commit)} · ${r.run ? "try " + r.attempt : "local"}`;
        byId("run").add(new Option(title, keyOf(r)));
    }
    for (const [key, [name, unit]] of Object.entries(metrics))
        byId("metric").add(new Option(`${name} (${unit})`, key));
    byId("metric").value = "stream_p95_ms";
    for (const id of controls) {
        const control = byId(id);
        if ([...control.options].some(o => o.value === params.get(id)))
            control.value = params.get(id);
        control.addEventListener("change", update);
    }
    byId("ranges").addEventListener("change", update);
    byId("filters").hidden = false;
    new ResizeObserver(drawPlot).observe(byId("history").parentElement);
    await update();
}

start().catch(fail);
