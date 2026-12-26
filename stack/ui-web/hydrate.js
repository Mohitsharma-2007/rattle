// Optional first-frame handler for mount(host, app, {hydrate}).
function warn(path, why) {
    console.warn("ui-web: " + why, path);
}

export function hydrate(host, app, {frame, build, childSpace, syncAttrs, release, report = warn}) {
    // Look one sibling ahead so a missing or extra child need not displace
    // the following nodes. An id can distinguish siblings with the same tag.
    function matches(node, tree) {
        if (!node || tree === undefined) return false;
        if (typeof tree === "string") return node.nodeType === Node.TEXT_NODE && node.data === tree;
        const [tag, attrs] = tree;
        if (node.localName !== tag || node.getAttribute("id") !== (attrs.id ?? null)) return false;
        if (tag !== "input" && tag !== "textarea" && tag !== "select") return true;
        const controlled = Object.hasOwn(attrs, "data-ui-field");
        if (controlled !== node.hasAttribute("data-ui-field")) return false;
        if (controlled && node.getAttribute("data-on-input") !== (attrs["data-on-input"] ?? null)) return false;
        if (tag === "select" && !controlled) return true;
        // Reusing a different control can redirect a draft to the wrong
        // handler. Match it before changing any attributes or reading edits.
        if (node.getAttribute("name") !== (attrs.name ?? null) ||
            node.getAttribute("form") !== (attrs.form ?? null)) return false;
        return tag !== "input" ||
            (node.getAttribute("type") || "text").toLowerCase() === (attrs.type || "text").toLowerCase();
    }

    function reconcile(parent, children, path = null) {
        for (let i = 0; i < children.length; i++) {
            const here = path === null ? [] : path.concat(i);
            const tree = children[i];
            const text = typeof tree === "string";
            const node = parent.childNodes[i];

            // The HTML parser drops empty text and joins adjacent text nodes.
            // Restore the indices the runtime will use without changing the text.
            if (tree === "" && !matches(node, tree)) {
                parent.insertBefore(parent.ownerDocument.createTextNode(""), node ?? null);
                continue;
            }
            if (text && node?.nodeType === Node.TEXT_NODE && node.data.startsWith(tree) &&
                node.data !== tree && typeof children[i + 1] === "string") {
                node.splitText(tree.length);
            }

            if (!matches(node, tree)) {
                if (matches(node?.nextSibling, tree)) {
                    report(here, "extra child");
                    node.remove();
                    i--;
                    continue;
                }
                if (!node || matches(node, children[i + 1])) {
                    report(here, "missing child");
                    parent.insertBefore(build(parent.ownerDocument, tree, childSpace(parent)), node ?? null);
                    continue;
                }
                if (!text || node.nodeType !== Node.TEXT_NODE) {
                    report(here, "different node");
                    node.replaceWith(build(parent.ownerDocument, tree, childSpace(parent)));
                    continue;
                }
            }

            if (text) {
                if (node.data !== tree) {
                    report(here, "different text");
                    node.data = tree;
                }
            } else {
                if (syncAttrs(node, tree[1])) report(here, "different attributes");
                reconcile(node, tree[2], here);
            }
        }
        while (parent.childNodes.length > children.length) {
            report(path === null ? [] : path.concat(children.length), "extra child");
            parent.childNodes[children.length].remove();
        }
    }

    const data = host.getAttribute("data-ui-state");
    if (data === null) throw new Error("ui-web: missing server state");
    const seed = new TextEncoder().encode(data);
    const address = app.ui_seed(seed.length);
    new Uint8Array(app.memory.buffer, address, seed.length).set(seed);
    const length = app.ui_hydrate();
    if (!length) throw new Error("ui-web: invalid server state");
    const tree = frame(length);
    release(host);
    const choices = editedFields(host).filter(field =>
        field.hasAttribute("data-ui-field") && (field.type === "radio" || field.localName === "select")
    ).map(field => ({
        field, value: field.value, name: field.name, form: field.form, listener: field.getAttribute("data-on-input"),
    }));
    reconcile(host, [tree]);
    for (const choice of choices) restoreChoice(host, choice);

    // A user may already have typed while Wasm was loading. Pass the
    // current value to this app only, without firing a synthetic DOM event.
    return editedFields(host);
}

// The parser keeps the selected node, but reconciliation can change
// that node's value or remove it. Follow the visitor's original value
// within its own control, falling back to the new model's default.
function restoreChoice(host, {field, value, name, form, listener}) {
    if (field.localName === "select") {
        if (!host.contains(field)) return;
        const options = Array.from(field.options);
        const match = options.findIndex(option => option.value === value);
        const next = match >= 0 ? match : options.findIndex(option => option.defaultSelected);
        if (field.selectedIndex !== next) field.selectedIndex = next;
        return;
    }
    const radios = host.querySelectorAll('input[type="radio"][data-ui-field]');
    const group = Array.from(radios).filter(node => node.form === form && node.name === name);
    const next = group.find(node => node.value === value && node.getAttribute("data-on-input") === listener)
        ?? group.find(node => node.defaultChecked);
    for (const node of group) {
        if (node.checked !== (node === next)) node.checked = node === next;
    }
}

function editedFields(host) {
    // Ancestors may own the input handler. Compare with the value the
    // browser exposes, including its normalization of line endings.
    return Array.from(host.querySelectorAll("input, textarea, select[data-ui-field]")).filter(field => {
        if (field.hasAttribute("data-ui-field")) {
            if (field.type === "checkbox") return field.checked !== field.defaultChecked;
            // Only the newly selected radio carries the group's edit.
            if (field.type === "radio") return field.checked && !field.defaultChecked;
            if (field.localName === "select") return field.selectedIndex >= 0 && !field.selectedOptions[0].defaultSelected;
        }
        if (field.localName === "textarea") {
            return field.value !== field.defaultValue.replace(/\r\n?/g, "\n");
        }
        return ["text", "search", "tel"].includes(field.type) &&
            field.value !== field.defaultValue.replace(/[\r\n]/g, "");
    });
}
