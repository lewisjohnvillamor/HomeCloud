-- Share passwords used to be hashed through the recovery-code normaliser,
-- which keeps only ASCII letters and digits and uppercases them. A
-- password in another script hashed as the empty string, and case and
-- punctuation counted for nothing.
--
-- New passwords are hashed exactly as typed. Links made before this keep
-- working: their hashes are marked as normalised, checked the old way
-- (with the empty-password hole closed in code), and re-hashed exactly
-- the first time the right password is given.
ALTER TABLE shares
    ADD COLUMN password_normalised boolean NOT NULL DEFAULT false;

UPDATE shares SET password_normalised = true WHERE password_hash IS NOT NULL;
