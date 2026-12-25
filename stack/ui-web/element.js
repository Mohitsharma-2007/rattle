import {mount} from "./ui.js";

// element.js: export an app as a custom element that plain HTML can use.
//
//     define("rattle-dial", () => new WebAssembly.Instance(module).exports, {attributes: ["value"]});
//     <rattle-dial value="3"></rattle-dial>
//
// Each element gets its own Wasm instance from `instantiate(element)` (which
// may return a promise) and shows the app in an open shadow root, so the page's
// styles and scripts cannot reach inside by accident. An observed attribute
// reaches the app as the custom event `ui-attribute` on its root element,
// with detail {"name", "value"} (value null once removed): listen with
// `data-on-ui-attribute`. Each event the app emits (`ui_web::emit::emit`)
// leaves the element as a CustomEvent that bubbles out of the shadow root.
// Moving the element keeps its app; removing it stops the app. If `instantiate`
// throws or rejects, the element dispatches `ui-error` with the error in
// `detail`, stays empty, and a later connect tries again.
export function define(tag, instantiate, {attributes = []} = {}) {
    class AppElement extends HTMLElement {
        static observedAttributes = [...attributes];
        #root = this.attachShadow({mode: "open"});
        #stop = null;
        #loading = false;

        async connectedCallback() {
            if (this.#stop || this.#loading) return;
            this.#loading = true;
            let app;
            try {
                app = await instantiate(this);
            } catch (error) {
                this.#loading = false;
                this.dispatchEvent(new CustomEvent("ui-error", {detail: error}));
                return;
            }
            this.#loading = false;
            // Removed while loading, or already started by a later connect.
            if (!this.isConnected || this.#stop) {
                app.ui_stop?.();
                return;
            }
            this.#stop = mount(this.#root, app, {
                emit: (name, detail) => this.dispatchEvent(
                    new CustomEvent(name, {detail, bubbles: true, composed: true})),
            });
            for (const name of attributes) {
                if (this.hasAttribute(name)) this.#attribute(name, this.getAttribute(name));
            }
            this.dispatchEvent(new Event("ui-ready"));
        }

        disconnectedCallback() {
            // A move disconnects and connects again at once: keep the app.
            queueMicrotask(() => {
                if (this.isConnected || !this.#stop) return;
                this.#stop();
                this.#stop = null;
            });
        }

        attributeChangedCallback(name, old, value) {
            if (this.#stop && old !== value) this.#attribute(name, value);
        }

        #attribute(name, value) {
            this.#root.firstElementChild?.dispatchEvent(
                new CustomEvent("ui-attribute", {detail: {name, value}}));
        }
    }
    customElements.define(tag, AppElement);
    return AppElement;
}
