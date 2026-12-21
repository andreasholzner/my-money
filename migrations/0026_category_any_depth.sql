-- Categories nest to any depth (US-43), lifting the one level of US-14:
-- the app keeps a category from being under itself or one of its own
-- subcategories.
DROP TRIGGER category_nests_one_level;
DROP TRIGGER category_stays_one_level;
