The word lists of the chat's filter (ssx-ui, src/game/word_filter.rs), compiled into the game. All six are read at once,
whatever the game's language.

A line of a language's list is a word and, after a colon, its other forms and spellings, separated by commas. A line
that begins with # is a remark.

  word        the whole word alone: "slut" is not found in "slutsky"
  *word*      anywhere in a word: the whole word around it is masked
  two words   a phrase; also found written as one word

Accents may be left out by the writer (encule is enculé), except the dots of ä, ö, ü and the tilde of ñ. A repeated
letter is found (sluuut), but a doubled letter of the list must be doubled in the line (Niger stays), and a single
consonant inside a word must not be just doubled (putto and saloppe stay).
In Japanese a word is found anywhere, but one that begins or ends in katakana only where the katakana ends, so
パチンコ stays as it is.

allowed.txt holds what is never masked. Its first part does work; its second part holds ordinary words that look like a
listed one, and the tests read every one of them.

Sources: the words are chosen from the "List of Dirty, Naughty, Obscene, and Otherwise Bad Words" (Shutterstock and
contributors, CC BY 4.0) and from cuss 2.2.0 (Titus Wormer, MIT); the other forms and allowed.txt are the port's own.
The attributions are in Engine/assets/licenses/chat-words.txt and THIRD_PARTY_NOTICES.txt.

What is chosen: slurs, severe insults and explicit sexual words. Left out: mild words and exclamations (shit, merde,
Scheiße, mierda, merda, cazzo, putain, coño), plain names of body parts, words that name a crime, and words that are
ordinary in another of the six languages or are a name (con, bite, negro, retard, finocchio, Dick, FDP, wog).
