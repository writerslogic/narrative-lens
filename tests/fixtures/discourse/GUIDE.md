# Discourse-mode labeling guide

Each item is one sentence from a novel. `~` is the sentence before it and `+`
the sentence after it; they are context only. Label the `>` sentence with one
mode. Judge what the sentence mainly does for the reader, by word count when it
does two things.

| Label | Use it when the sentence mainly… |
|---|---|
| `dialogue` | is quoted speech, with or without a speech tag or a short beat. At least half its words are inside quotation marks. A letter or note quoted in full counts. |
| `action` | narrates events happening in the scene: someone does something, something happens, people move, arrive, look, take, give. Includes reported speech acts told as events ("she refused him"). |
| `description` | depicts how a place, person or thing looks, sounds or is at this moment. Nothing happens. Includes a character's appearance or manner as observed from outside. |
| `interiority` | reports a character's thought, feeling, memory, perception or wish with attribution or a mental-state word ("she thought", "he felt", "I wondered", "Elizabeth was pleased"). In first-person narration, the narrator's feelings at the time of the scene. |
| `free_indirect` | gives a character's thought or judgment in the narrator's voice with no attribution: the tense and person are the narrator's, but the opinion, question, exclamation or wording is the character's ("What could he mean by it?", "It was too provoking."). |
| `exposition` | tells the reader background, history, habits, circumstances, or general truths; summarizes a stretch of time; or is the narrator commenting to the reader. Not tied to the present moment of a scene. |
| `other` | is none of these or cannot be judged: headings, verse, lists, fragments of a split sentence, text that is not narrative prose. |

## Deciding between neighbors

- **interiority or free_indirect.** If the sentence names the mental act or
  state ("she felt", "he knew", "was astonished"), it is `interiority`. If the
  thought is simply stated as if true, and the context shows it is the
  character's view, it is `free_indirect`.
- **free_indirect or exposition.** A judgment the narrator makes to the reader
  in their own right is `exposition`. If the context shows a character is
  thinking it in the scene, it is `free_indirect`. When the context does not
  decide, choose `exposition`.
- **action or exposition.** One occasion in a scene is `action`. Repeated or
  habitual events ("every morning she would…"), and events summarized across
  days or longer, are `exposition`.
- **action or description.** Verbs of state and position with nothing changing
  ("the house stood", "he was tall") are `description`. A change or an act is
  `action`.
- **dialogue with narration.** A speech tag, or a tag with a short beat, counts
  as dialogue, including when the splitter separated it from its quote ("asked
  Madame Defarge, with a lowering smile."). When the narration around a quote is
  longer than the quote and does more than tag it, label what the narration does.
- **speech without marks.** A sentence inside a longer quotation may show no
  quotation mark. If the three sentences show it is spoken (address to "you",
  an open quote in the `~` line), it is `dialogue`. A story told inside a speech
  that shows no such sign is labeled by what it narrates.
- **first-person narrators.** The narrator telling what they did is `action`;
  what they felt then is `interiority`; what they explain or reflect on now, to
  the reader, is `exposition`.

Do not use knowledge of the book beyond the three sentences shown. Do not look
at any classifier output while labeling.
