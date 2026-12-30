CREATE TABLE product_publications(
 method text NOT NULL,
 product text NOT NULL,
 base_revision text NOT NULL,
 revision bigint NOT NULL DEFAULT nextval('entity_id'),
 title text NOT NULL CHECK(length(title) BETWEEN 1 AND 96),
 bonus_minor bigint NOT NULL CHECK(bonus_minor>=0),
 enabled boolean NOT NULL,
 PRIMARY KEY(method,product)
);
