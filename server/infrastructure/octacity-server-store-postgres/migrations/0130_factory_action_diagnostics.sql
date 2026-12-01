-- Migration 0131 invalidates derived descriptions by format revision. Leaving
-- the previous rows readable also avoids reversing the worker's lock order.
SELECT 1;
