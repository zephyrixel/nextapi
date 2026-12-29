-- C and renewal locate the complete lease set by holder, without scanning
-- other accounts' in-flight requests or relying on the layout of the PK.
CREATE INDEX slot_owner ON slot(holder,generation);
