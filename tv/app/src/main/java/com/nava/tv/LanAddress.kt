package com.nava.tv

import java.net.Inet4Address
import java.net.InetAddress
import java.net.NetworkInterface
import java.util.Locale

/** Finds the TV's LAN IPv4 address so the phone on the same Wi-Fi can reach the QR page. */
object LanAddress {
    /**
     * Pure selection logic (unit-tested): prefers Wi-Fi, then Ethernet, then any other
     * non-loopback site-local IPv4 interface.
     */
    fun pickIpv4(candidates: List<Pair<String, List<InetAddress>>>): String? {
        var best: String? = null
        var bestRank = Int.MAX_VALUE
        for ((name, addrs) in candidates) {
            val n = name.lowercase(Locale.US)
            val rank = when {
                n.startsWith("wlan") || n.startsWith("wifi") || n.startsWith("wi-fi") -> 0
                n.startsWith("eth") || n.startsWith("en") -> 1
                n.startsWith("ap") || n.startsWith("swlan") || n.startsWith("wlan") -> 3
                else -> 2
            }
            for (a in addrs) {
                if (a !is Inet4Address) continue
                if (a.isLoopbackAddress || a.isLinkLocalAddress || a.isAnyLocalAddress || a.isMulticastAddress) continue
                if (!a.isSiteLocalAddress) continue
                if (rank < bestRank) {
                    bestRank = rank
                    best = a.hostAddress
                }
            }
        }
        return best
    }

    fun currentIpv4(): String? {
        val list = ArrayList<Pair<String, List<InetAddress>>>()
        try {
            val en = NetworkInterface.getNetworkInterfaces() ?: return null
            while (en.hasMoreElements()) {
                val iface = en.nextElement()
                if (!iface.isUp || iface.isLoopback) continue
                val addrs = ArrayList<InetAddress>()
                val ea = iface.inetAddresses
                while (ea.hasMoreElements()) addrs.add(ea.nextElement())
                list.add(Pair(iface.name ?: "", addrs))
            }
        } catch (_: Throwable) {
            return null
        }
        return pickIpv4(list)
    }
}
