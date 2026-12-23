// The language model behind meaning search, and how texts are put to it. learned.json only fits this model and wording.
export const MODEL = "hf:ggml-org/embeddinggemma-300M-GGUF/embeddinggemma-300M-Q8_0.gguf";
export const asMessage = (text) => `task: classification | query: ${text}`, asNote = (text) => `title: none | text: ${text}`;
