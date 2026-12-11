-- Search in Chinese and Japanese. These languages don't separate words with spaces, so the `simple`
-- parser would index a whole sentence as one word and a search for a word inside it would find
-- nothing. The index now puts spaces around every Han ideograph and kana character (each becomes a
-- word of its own) and treats CJK punctuation like ASCII punctuation. The search side (src/search.rs)
-- splits queries the same way and looks for the characters as a phrase, in order.
--
-- A generated column's expression can't be changed in PostgreSQL 16, so the column is recreated
-- (the table is rewritten once). The ranges are written as \uXXXX regex escapes so that editors
-- can't normalize them; they match is_separator() and is_cjk() in src/search.rs.
ALTER TABLE messages DROP COLUMN search_vector;
ALTER TABLE messages ADD COLUMN search_vector tsvector GENERATED ALWAYS AS (
    to_tsvector('rustmail_search'::regconfig, regexp_replace(regexp_replace(
        coalesce(subject, '') || ' ' || coalesce(from_addr, '') || ' ' || coalesce(from_name, '') || ' ' ||
        coalesce(to_addrs, '') || ' ' || coalesce(text_body, ''),
        '[!-/:-@[-`{-~\u3000-\u303F\uFF01-\uFF0F\uFF1A-\uFF20\uFF3B-\uFF40\uFF5B-\uFF65]+', ' ', 'g'),
        '([\u3040-\u30FF\u3400-\u4DBF\u4E00-\u9FFF\uF900-\uFAFF])', ' \1 ', 'g'))
) STORED;
CREATE INDEX messages_search_idx ON messages USING GIN (search_vector);
