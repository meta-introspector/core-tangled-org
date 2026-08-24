package knotstream

import (
	"github.com/prometheus/client_golang/prometheus"
	"github.com/prometheus/client_golang/prometheus/promauto"
)

var (
	firehoseRefOpsReceived = promauto.NewCounter(prometheus.CounterOpts{
		Name: "knotmirror_firehose_ref_ops_received_total",
		Help: "Total number of git.ref ops received from knot firehoses",
	})
	firehoseRefOpsProcessed = promauto.NewCounter(prometheus.CounterOpts{
		Name: "knotmirror_firehose_ref_ops_processed_total",
		Help: "Total number of git.ref ops that marked a repo desynchronized",
	})
	firehoseRefOpsFailed = promauto.NewCounter(prometheus.CounterOpts{
		Name: "knotmirror_firehose_ref_ops_failed_total",
		Help: "Total number of git.ref ops whose desynchronization mark failed",
	})
	firehoseRefOpsSkipped = promauto.NewCounter(prometheus.CounterOpts{
		Name: "knotmirror_firehose_ref_ops_skipped_total",
		Help: "Total number of git.ref ops skipped (unknown or non-active repo)",
	})
)

var connectedInbound = promauto.NewGauge(prometheus.GaugeOpts{
	Name: "knotmirror_connected_inbound",
	Help: "Number of inbound knot firehoses we are consuming",
})
