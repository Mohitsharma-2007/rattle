// Copyright 2026 Open Rattle contributors
// SPDX-License-Identifier: Apache-2.0
// Runs an app's heavy functions (`ui_web::workers`) in browser workers.
//
//     mount(host, instance.exports, {work: workers(module)});
//
// `module` is the WebAssembly.Module the page's instance was made from. Each
// call gets a worker of its own with a new instance, so a panic or a cancel
// can end it at any point. The worker comes from a blob: URL: a Content
// Security Policy needs `worker-src blob:`.

const SOURCE = `onmessage = ({data: [module, index, input]}) => {
    const app = new WebAssembly.Instance(module).exports;
    // Get the pointer first: allocating may grow memory and detach its old buffer.
    const bytes = length => {
        const address = app.ui_work_bytes(length);
        return new Uint8Array(app.memory.buffer, address, length);
    };
    const text = new TextEncoder().encode(input);
    bytes(text.length).set(text);
    postMessage(new TextDecoder().decode(bytes(app.ui_work(index))));
};`;

export function workers(module) {
    let url;
    // The promise stays open when `signal` ends the work: the app has
    // stopped, or has put something else on the channel.
    return (index, input, signal) => new Promise((done, fail) => {
        if (signal.aborted) return;
        url ??= URL.createObjectURL(new Blob([SOURCE], {type: "text/javascript"}));
        const worker = new Worker(url);
        const stop = () => worker.terminate();
        signal.addEventListener("abort", stop);
        const end = settle => {
            signal.removeEventListener("abort", stop);
            stop();
            settle();
        };
        worker.onmessage = ({data}) => end(() => done(data));
        worker.onerror = event => {
            event.preventDefault();
            end(() => fail(new Error(event.message || "the worker did not start")));
        };
        worker.postMessage([module, index, input]);
    });
}
