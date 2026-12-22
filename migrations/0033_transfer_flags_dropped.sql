-- What a leg's status says now (ADR-0010): whether the app matched a
-- transfer, the owner made one, or said a leg is none.
ALTER TABLE txn DROP COLUMN transfer;
ALTER TABLE txn DROP COLUMN transfer_by_owner;
ALTER TABLE leg DROP COLUMN not_transfer;
