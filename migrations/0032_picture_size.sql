-- How large a picture is, the way it is meant to be seen.
--
-- The photo pages show whole pictures at their own proportions. Knowing
-- the shape before the picture arrives is what keeps the page from
-- jumping as they load.
--
-- NULL means nobody has looked; zero means someone looked and could not
-- tell, so it is not looked at again. Both columns are nullable with no
-- default, so adding them does not rewrite the table. The background
-- metadata pass fills them in for photos already catalogued.
ALTER TABLE items
    ADD COLUMN picture_width integer,
    ADD COLUMN picture_height integer;
