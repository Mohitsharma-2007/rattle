//! Answers of vLLM 0.27.1 with the model `ibm-granite/granite-4.2-3b`,
//! recorded byte for byte from its socket on 23 December 2026. The question was
//! "What is a café?", after the instruction to answer in one short sentence.

/// The model was finished.
pub(super) const WHOLE: &str = "\
HTTP/1.1 200 OK\r\n\
date: Wed, 23 Dec 2026 03:11:38 GMT\r\n\
server: uvicorn\r\n\
content-length: 792\r\n\
content-type: application/json\r\n\
connection: close\r\n\
\r\n{\"id\":\"chatcmpl-80cdef5db5850559\",\"object\":\"chat.completion\",\"created\":1797995499,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":\"A café is a small restaurant or shop where people can sit and enjoy coffee, tea, or other drinks and light meals.\",\"refusal\":null,\"annotations\":null,\"audio\":null,\"function_call\":null,\"reasoning\":null},\"logprobs\":null,\"finish_reason\":\"stop\",\"stop_reason\":null,\"token_ids\":null,\"routed_experts\":null}],\"service_tier\":null,\"system_fingerprint\":\"vllm-0.27.1+93523f72.dev-51ceced5\",\"usage\":{\"prompt_tokens\":26,\"total_tokens\":52,\"completion_tokens\":26,\"prompt_tokens_details\":null},\"prompt_logprobs\":null,\"prompt_token_ids\":null,\"prompt_text\":null,\"kv_transfer_params\":null,\"ec_transfer_params\":null,\"metrics\":null}";

/// At most 4 tokens, all of which went into reasoning.
pub(super) const WHOLE_LENGTH: &str = "\
HTTP/1.1 200 OK\r\n\
date: Wed, 23 Dec 2026 03:11:19 GMT\r\n\
server: uvicorn\r\n\
content-length: 693\r\n\
content-type: application/json\r\n\
connection: close\r\n\
\r\n{\"id\":\"chatcmpl-9a2e1caa14e82e70\",\"object\":\"chat.completion\",\"created\":1797995480,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"message\":{\"role\":\"assistant\",\"content\":null,\"refusal\":null,\"annotations\":null,\"audio\":null,\"function_call\":null,\"reasoning\":\"Okay, the user\"},\"logprobs\":null,\"finish_reason\":\"length\",\"stop_reason\":null,\"token_ids\":null,\"routed_experts\":null}],\"service_tier\":null,\"system_fingerprint\":\"vllm-0.27.1+93523f72.dev-51ceced5\",\"usage\":{\"prompt_tokens\":26,\"total_tokens\":30,\"completion_tokens\":4,\"prompt_tokens_details\":null},\"prompt_logprobs\":null,\"prompt_token_ids\":null,\"prompt_text\":null,\"kv_transfer_params\":null,\"ec_transfer_params\":null,\"metrics\":null}";

/// The same answer as `WHOLE`, streamed, with the usage asked for.
pub(super) const STREAM: &str = "\
HTTP/1.1 200 OK\r\n\
date: Wed, 23 Dec 2026 03:11:42 GMT\r\n\
server: uvicorn\r\n\
content-type: text/event-stream; charset=utf-8\r\n\
connection: close\r\n\
transfer-encoding: chunked\r\n\
\r\n\
117\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"logprobs\":null,\"finish_reason\":null}],\"prompt_token_ids\":null,\"prompt_text\":null}\n\n\r\n\
eb\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\"A\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" café\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ed\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" is\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ec\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" a\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" small\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f5\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" restaurant\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ed\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" or\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ef\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" shop\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" where\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f1\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" people\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ee\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" can\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ee\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" sit\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ee\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" and\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" enjoy\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f1\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" coffee\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
eb\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\",\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ee\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" tea\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
eb\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\",\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ed\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" or\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" other\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f1\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" drinks\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ee\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" and\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" light\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\" meals\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
eb\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"content\":\".\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f3\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{},\"logprobs\":null,\"finish_reason\":\"stop\",\"stop_reason\":null,\"token_ids\":null}]}\n\n\r\n\
111\r\n\
data: {\"id\":\"chatcmpl-9f1d8dda4ec25f6f\",\"object\":\"chat.completion.chunk\",\"created\":1797995502,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[],\"usage\":{\"prompt_tokens\":26,\"total_tokens\":52,\"completion_tokens\":26},\"system_fingerprint\":\"vllm-0.27.1+93523f72.dev-51ceced5\"}\n\n\r\n\
e\r\n\
data: [DONE]\n\n\r\n\
0\r\n\
\r\n";

/// As `WHOLE_LENGTH`, streamed.
pub(super) const STREAM_LENGTH: &str = "\
HTTP/1.1 200 OK\r\n\
date: Wed, 23 Dec 2026 03:11:28 GMT\r\n\
server: uvicorn\r\n\
content-type: text/event-stream; charset=utf-8\r\n\
connection: close\r\n\
transfer-encoding: chunked\r\n\
\r\n\
117\r\n\
data: {\"id\":\"chatcmpl-ab3afb6c3c40967c\",\"object\":\"chat.completion.chunk\",\"created\":1797995488,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"role\":\"assistant\",\"content\":\"\"},\"logprobs\":null,\"finish_reason\":null}],\"prompt_token_ids\":null,\"prompt_text\":null}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-ab3afb6c3c40967c\",\"object\":\"chat.completion.chunk\",\"created\":1797995488,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\"Okay\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
ed\r\n\
data: {\"id\":\"chatcmpl-ab3afb6c3c40967c\",\"object\":\"chat.completion.chunk\",\"created\":1797995488,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\",\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
f0\r\n\
data: {\"id\":\"chatcmpl-ab3afb6c3c40967c\",\"object\":\"chat.completion.chunk\",\"created\":1797995488,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\" the\"},\"logprobs\":null,\"finish_reason\":null,\"token_ids\":null}]}\n\n\r\n\
141\r\n\
data: {\"id\":\"chatcmpl-ab3afb6c3c40967c\",\"object\":\"chat.completion.chunk\",\"created\":1797995488,\"model\":\"ibm-granite/granite-4.2-3b\",\"choices\":[{\"index\":0,\"delta\":{\"reasoning\":\" user\"},\"logprobs\":null,\"finish_reason\":\"length\",\"stop_reason\":null,\"token_ids\":null}],\"system_fingerprint\":\"vllm-0.27.1+93523f72.dev-51ceced5\"}\n\n\r\n\
e\r\n\
data: [DONE]\n\n\r\n\
0\r\n\
\r\n";

/// For a model that the service does not have.
pub(super) const NO_SUCH_MODEL: &str = "\
HTTP/1.1 404 Not Found\r\n\
date: Wed, 23 Dec 2026 03:11:29 GMT\r\n\
server: uvicorn\r\n\
content-length: 115\r\n\
content-type: application/json\r\n\
connection: close\r\n\
\r\n{\"error\":{\"message\":\"The model `no-such-model` does not exist.\",\"type\":\"NotFoundError\",\"param\":\"model\",\"code\":404}}";
